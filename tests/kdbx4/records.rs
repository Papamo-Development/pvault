// SPDX-License-Identifier: GPL-2.0-only OR GPL-3.0-only
// Copyright (C) 2026 KeePassXC Team <team@keepassxc.org>
// Port of testAttachmentIndexStability and the persistence checks of
// testCustomData, KeePassXC 2.8.0 tests/TestKdbx4.cpp.
use keepassxcr::{
    Credentials, Database, Entry, Group, KdbxFile,
    format::{VariantValue as V, read_variant_map, write_variant_map},
    model::{Attachment, RawElement},
};
use pvault_store::manage::{Change, Item::*};
use std::collections::BTreeMap;

fn roundtrip(file: KdbxFile) -> KdbxFile {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("records.kdbx");
    let credentials = Credentials::password("test");
    pvault_store::save_new(file, &credentials, &path).unwrap();
    super::check_with_keepassxc(&path);
    KdbxFile::open(path, &credentials).unwrap()
}
fn data(items: &[(&str, &str)]) -> RawElement {
    let body = items
        .iter()
        .map(|(k, v)| format!("<Item><Key>{k}</Key><Value>{v}</Value></Item>"))
        .collect::<String>();
    RawElement::new(
        "CustomData".into(),
        format!("<CustomData>{body}</CustomData>"),
    )
}
#[test]
fn attachment_index_stability() {
    let mut db = Database::new("Root".into());
    let mut group = Group::new("Group".into());
    let mut shared = Group::new("Shared".into());
    shared
        .extra_mut()
        .push(data(&[("KeeShare/Reference", "shared")]));
    let shared_id = shared.uuid();
    let binaries = [("a", "qwerty"), ("b", "asdf"), ("x", "zxcv"), ("y", "zxcv")];
    let mut ids = vec![];
    for (g, count) in [(db.root_mut(), 1), (&mut group, 2), (&mut shared, 4)] {
        let mut e = Entry::new(format!("Entry {count}"));
        for (k, b) in &binaries[..count] {
            e.attachments_mut()
                .push(Attachment::new(k.to_string(), b.as_bytes().to_vec()));
        }
        ids.push((e.uuid(), count));
        g.entries_mut().push(e);
    }
    group.groups_mut().push(shared);
    db.root_mut().groups_mut().push(group);
    let file = KdbxFile::new(db);
    let mut legacy = file.clone();
    legacy.database.root_mut().groups_mut()[0].groups_mut()[0]
        .extra_mut()
        .clear();
    pvault_store::change_kdf(&mut legacy, super::compat::aes(true)).unwrap();
    verify_export(&legacy);
    let legacy = roundtrip(legacy);
    assert_eq!(legacy.version, keepassxcr::format::KdbxVersion::V3_1);
    verify_export(&file);
    let file = roundtrip(file);
    let root = file.database.root();
    assert!(
        root.group_by_uuid(shared_id)
            .unwrap()
            .extra()
            .iter()
            .any(|x| x.xml().contains("KeeShare/Reference"))
    );
    for db in [root, legacy.database.root()] {
        for &(id, count) in &ids {
            let a = db.entry_by_uuid(id).unwrap().attachments();
            assert_eq!(
                a.iter()
                    .map(|item| item.data())
                    .collect::<std::collections::BTreeSet<_>>()
                    .len(),
                count.min(3)
            );
            assert_eq!(a.len(), count);
            for (k, b) in &binaries[..count] {
                assert!(a.iter().any(|x| x.name() == *k && x.data() == b.as_bytes()));
            }
        }
    }
}
#[test]
fn typed_public_and_unicode_custom_data() {
    let mut file = KdbxFile::new(Database::new("Root".into()));
    let map = BTreeMap::from([
        ("CD1".into(), V::Int32(123)),
        ("CD2".into(), V::Bool(true)),
        ("CD3".into(), V::String("abcäöü".into())),
        (
            "CD4".into(),
            V::ByteArray(vec![0xab, 0xab, 0xa1, 0x23, 0xff]),
        ),
    ]);
    let mut bytes = vec![];
    write_variant_map(&mut bytes, &map).unwrap();
    file.public_custom_data = Some(bytes);
    let items = [
        ("CD1", "abcäöü"),
        ("CD2", "Hello World"),
        ("LastModified", "2026-01-01T00:00:00Z"),
    ];
    let marker = data(&items);
    let db = &mut file.database;
    db.meta_mut().extra_mut().push(marker.clone());
    db.root_mut().extra_mut().push(marker.clone());
    let mut group = Group::new("Group".into());
    group.extra_mut().push(marker.clone());
    let mut e = Entry::new("Record".into());
    e.extra_mut().push(marker);
    let expected_size: usize = items.iter().map(|(k, v)| k.len() + v.len()).sum();
    let mut extended = items.to_vec();
    extended.push(("additional item", "foobar"));
    e.extra_mut()[0] = data(&extended);
    check_custom(
        &e.extra()[0],
        &extended,
        expected_size + "additional itemfoobar".len(),
    );
    e.extra_mut()[0] = data(&items);
    check_custom(&e.clone().extra()[0], &items, expected_size);
    check_custom(&group.clone().extra()[0], &items, expected_size);
    let id = e.uuid();
    let gid = group.uuid();
    group.entries_mut().push(e.clone());
    db.root_mut().groups_mut().push(group.clone());
    let result = roundtrip(file);
    let public = result.public_custom_data.unwrap();
    assert!(read_variant_map(&mut public.as_slice()).unwrap() == map);
    let root = result.database.root();
    for extra in [
        result.database.meta().extra(),
        root.extra(),
        root.group_by_uuid(gid).unwrap().extra(),
        root.entry_by_uuid(id).unwrap().extra(),
    ] {
        let custom = extra.iter().find(|x| x.name() == "CustomData").unwrap();
        check_custom(custom, &items, expected_size);
    }
}
fn check_custom(raw: &RawElement, items: &[(&str, &str)], size: usize) {
    let doc = roxmltree::Document::parse(raw.xml()).unwrap();
    let actual = doc
        .root_element()
        .children()
        .filter(|x| x.has_tag_name("Item"))
        .map(|x| {
            let get = |name: &str| {
                x.children()
                    .find(|n| n.has_tag_name(name))
                    .unwrap()
                    .text()
                    .unwrap()
            };
            (get("Key"), get("Value"))
        })
        .collect::<Vec<_>>();
    assert!(actual == items);
    assert_eq!(
        actual.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>(),
        size
    );
}
#[test]
fn managed_entry_lifecycle() {
    let mut db = Database::new("Root".into());
    db.meta_mut().set_recycle_bin_enabled(true);
    let root = db.root().uuid();
    let e = Entry::new("Login".into());
    let id = e.uuid();
    db.root_mut().entries_mut().push(e);
    let work = Change::Create(root, "Work".into())
        .apply(&mut db, None)
        .unwrap();
    Change::Rename(work, "Renamed".into())
        .apply(&mut db, None)
        .unwrap();
    Change::Move(Login(id), work).apply(&mut db, None).unwrap();
    assert!(
        Change::Move(Folder(work), work)
            .apply(&mut db, None)
            .is_err()
    );
    assert!(Change::Duplicate(id).apply(&mut db, Some(work)).is_err());
    assert!(
        Change::Move(Login(id), root)
            .apply(&mut db, Some(root))
            .is_err()
    );
    Change::Field(id, "PIN".into(), Some("fixture".into()))
        .apply(&mut db, None)
        .unwrap();
    Change::Attach(id, Attachment::new("note".into(), vec![1, 2, 3]))
        .apply(&mut db, None)
        .unwrap();
    Change::Detach(id, 0).apply(&mut db, None).unwrap();
    Change::Field(id, "PIN".into(), None)
        .apply(&mut db, None)
        .unwrap();
    assert!(
        db.root()
            .entry_by_uuid(id)
            .unwrap()
            .custom_fields()
            .is_empty()
    );
    Change::Version(id, 2).apply(&mut db, None).unwrap();
    let copy = Change::Duplicate(id).apply(&mut db, None).unwrap();
    assert_ne!(copy, id);
    assert!(db.root().entry_by_uuid(copy).unwrap().history().is_empty());
    Change::Trash(Login(copy)).apply(&mut db, None).unwrap();
    Change::Purge(Login(copy)).apply(&mut db, None).unwrap();
    Change::Trash(Login(id)).apply(&mut db, None).unwrap();
    let mut db = roundtrip(KdbxFile::new(db)).database;
    assert!(db.in_recycle_bin(id));
    Change::Restore(Login(id)).apply(&mut db, None).unwrap();
    assert_eq!(db.root().parent_of_entry(id), Some(work));
    Change::Trash(Folder(work)).apply(&mut db, None).unwrap();
    Change::Restore(Folder(work)).apply(&mut db, None).unwrap();
    db.meta_mut().set_recycle_bin_enabled(false);
    assert!(Change::Trash(Login(id)).apply(&mut db, None).is_err());
    let file = roundtrip(KdbxFile::new(db));
    let root = file.database.root();
    let e = root.entry_by_uuid(id).unwrap();
    assert!(e.protected_fields().contains("PIN") && e.attachments()[0].data() == [1, 2, 3]);
    assert!(e.history().len() >= 5 && root.entry_by_uuid(copy).is_none());
    assert!(root.group_by_uuid(work).unwrap().name() == "Renamed");
}

fn verify_export(file: &KdbxFile) {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let Some(cli) = std::env::var_os("PVAULT_TEST_KEEPASSXC_CLI") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("export.kdbx");
    pvault_store::save_new(file.clone(), &Credentials::password("test"), &path).unwrap();
    for key in ["x", "y"] {
        let out = dir.path().join(key);
        let mut child = Command::new(&cli)
            .args(["attachment-export", "--quiet"])
            .arg(&path)
            .args(["Group/Shared/Entry 4", key])
            .arg(&out)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(b"test\n").unwrap();
        assert!(child.wait().unwrap().success());
        assert!(std::fs::read(out).unwrap() == b"zxcv");
    }
}

#[test]
fn merge_skips_trash_and_archive_and_preserves_source() {
    use pvault_store::manage::{ARCHIVE_FIELD, merge_logins};
    let mut target = Database::new("Target".into());
    let mut source = Database::new("Source".into());
    let mut linked = Entry::new("Messages".into());
    linked.set_custom_field(ARCHIVE_FIELD.into(), "synthetic".into(), true);
    let mut live = Entry::new("Live".into());
    live.attachments_mut()
        .push(Attachment::new("a.bin".into(), vec![4, 2]));
    let id = live.uuid();
    let deleted = Entry::new("Removed".into());
    let removed = deleted.uuid();
    source
        .root_mut()
        .entries_mut()
        .extend([linked, live, deleted]);
    source.meta_mut().set_recycle_bin_enabled(true);
    Change::Trash(Login(removed))
        .apply(&mut source, None)
        .unwrap();
    merge_logins(&mut target, &source).unwrap();
    assert!(source.root().entries().len() == 2 && source.in_recycle_bin(removed));
    assert!(target.root().descendant_uuids() == [id]);
    let reopened = roundtrip(KdbxFile::new(target));
    assert!(
        reopened
            .database
            .root()
            .entry_by_uuid(id)
            .unwrap()
            .attachments()[0]
            .data()
            == [4, 2]
    );
}

#[test]
fn cancelled_draft_does_not_mutate_original() {
    let entry = Entry::new("Draft".into());
    let mut draft = entry.clone();
    let id = entry.uuid();
    Change::Field(id, "custom".into(), Some("sample".into()))
        .edit_draft(&mut draft)
        .unwrap();
    Change::Attach(id, Attachment::new("example".into(), vec![1]))
        .edit_draft(&mut draft)
        .unwrap();
    assert!(
        Change::Field(id, "Password".into(), None)
            .edit_draft(&mut draft)
            .is_err()
    );
    assert!(entry.attachments().is_empty() && entry.custom_fields().is_empty());
    assert!(draft.history().is_empty() && draft.protected_fields().contains("custom"));
}
