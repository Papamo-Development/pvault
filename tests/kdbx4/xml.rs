// SPDX-License-Identifier: GPL-2.0-only OR GPL-3.0-only
// Copyright (C) 2026 KeePassXC Team <team@keepassxc.org>
// TestKeePass2Format XML assertions. Use the upstream fixture as an independent
// field-by-field oracle, including attributes that the codec preserves verbatim.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use keepassxcr::{
    crypto::ProtectedStreamAlgo as Stream,
    model::{Times, Timestamp},
    secrecy::ExposeSecret,
    xml::{BinaryPool, import_xml, write_database},
};
use roxmltree::{Document, Node};
use std::io::Read;
use uuid::Uuid;
const XML: &str = include_str!("../fixtures/keepassxc/NewDatabase.xml");

fn child<'a>(node: Node<'a, 'a>, tag: &str) -> Node<'a, 'a> {
    node.children()
        .find(|n| n.has_tag_name(tag))
        .expect("fixture node")
}
fn value<'a>(node: Node<'a, 'a>, tag: &str) -> &'a str {
    child(node, tag).text().unwrap_or_default()
}
fn uuid(node: Node, tag: &str) -> Uuid {
    Uuid::from_slice(&STANDARD.decode(value(node, tag)).unwrap()).unwrap()
}
fn time(node: Node, tag: &str) -> Timestamp {
    Timestamp::parse(value(node, tag)).unwrap()
}
fn times(node: Node, t: &Times) {
    let n = child(node, "Times");
    assert_eq!(t.creation, time(n, "CreationTime"));
    assert_eq!(t.last_access, time(n, "LastAccessTime"));
    assert_eq!(t.last_modification, time(n, "LastModificationTime"));
    assert_eq!(t.location_changed, time(n, "LocationChanged"));
    assert_eq!(t.expiry, time(n, "ExpiryTime"));
    assert_eq!(t.expires, value(n, "Expires") == "True");
    assert_eq!(
        t.usage_count,
        value(n, "UsageCount").parse::<u64>().unwrap()
    );
}
fn preserved(n: Node, extra: &[RawElement], excluded: &[&str]) {
    for e in n.children().filter(Node::is_element) {
        let tag = e.tag_name().name();
        if excluded.contains(&tag) {
            continue;
        }
        assert!(
            extra
                .iter()
                .any(|x| x.name() == tag && x.xml() == &XML[e.range()]),
            "missing or changed fixture element {tag}"
        );
    }
}
fn metadata(m: Node, db: &Database, original: bool) {
    let meta = db.meta();
    if original {
        assert!(meta.generator() == value(m, "Generator"));
    }
    assert!(
        meta.name() == value(m, "DatabaseName")
            && meta.description() == value(m, "DatabaseDescription")
    );
    assert_eq!(meta.history_limits().max_items, -1);
    assert_eq!(meta.history_limits().max_size, 5242880);
    assert!(meta.recycle_bin_enabled());
    assert_eq!(meta.recycle_bin(), Some(db.root().groups()[2].uuid()));
    assert_eq!(meta.recycle_bin_changed(), time(m, "RecycleBinChanged"));
    assert_eq!(uuid(m, "LastSelectedGroup"), uuid(m, "LastTopVisibleGroup"));
    assert!(
        db.root()
            .group_by_uuid(uuid(m, "LastSelectedGroup"))
            .is_some()
    );
    assert!(uuid(m, "EntryTemplatesGroup").is_nil());
    preserved(
        m,
        meta.extra(),
        &[
            "Generator",
            "DatabaseName",
            "DatabaseDescription",
            "HistoryMaxItems",
            "HistoryMaxSize",
            "Binaries",
            "CustomIcons",
            "RecycleBinUUID",
            "RecycleBinChanged",
            "RecycleBinEnabled",
        ],
    );
    let icons = meta.custom_icons();
    assert_eq!(icons.len(), 1);
    let icon = child(child(m, "CustomIcons"), "Icon");
    assert!(icons[0].xml() == &XML[icon.range()]);
    assert!(
        STANDARD
            .decode(value(icon, "Data"))
            .unwrap()
            .starts_with(b"\x89PNG")
    );
    assert_eq!(
        uuid(icon, "UUID"),
        uuid(
            entries(child(child(m.parent().unwrap(), "Root"), "Group"))[1],
            "CustomIconUUID"
        )
    );
}
fn entries<'a>(n: Node<'a, 'a>) -> Vec<Node<'a, 'a>> {
    n.children().filter(|x| x.has_tag_name("Entry")).collect()
}
fn groups(n: Node, g: &Group, original: bool) {
    assert_eq!(g.uuid(), uuid(n, "UUID"));
    assert!(g.name() == value(n, "Name"));
    times(n, g.times());
    preserved(n, g.extra(), &["UUID", "Name", "Times", "Entry", "Group"]);
    let children: Vec<_> = n.children().filter(|x| x.has_tag_name("Group")).collect();
    assert_eq!(children.len(), g.groups().len());
    for (node, group) in children.into_iter().zip(g.groups()) {
        groups(node, group, original);
    }
    check_entries(n, g.entries(), original);
}
fn check_entries(n: Node, items: &[Entry], original: bool) {
    let expected = entries(n);
    assert_eq!(expected.len(), items.len());
    for (node, e) in expected.into_iter().zip(items) {
        assert_eq!(e.uuid(), uuid(node, "UUID"));
        times(node, e.times());
        preserved(
            node,
            e.extra(),
            &["UUID", "Times", "String", "Binary", "History", "Tags"],
        );
        assert!(e.tags().join(",") == value(node, "Tags"));
        check_strings(node, e, original);
        check_attachments(node, e);
        if let Some(history) = node.children().find(|x| x.has_tag_name("History")) {
            check_entries(history, e.history(), original);
        } else {
            assert!(e.history().is_empty());
        }
    }
}
fn check_strings(n: Node, e: &Entry, original: bool) {
    let mut count = 0;
    for s in n.children().filter(|x| x.has_tag_name("String")) {
        count += 1;
        let k = value(s, "Key");
        let actual = match k {
            "Title" => e.title(),
            "Password" => e.password().expose_secret(),
            "UserName" => e.username(),
            "URL" => e.url(),
            "Notes" => e.notes(),
            _ => e.custom_fields()[k].as_str(),
        };
        assert!(actual == value(s, "Value"), "fixture attribute changed");
        let protected = child(s, "Value").attribute("ProtectInMemory") == Some("True");
        if original || protected {
            assert_eq!(e.protected_fields().contains(k), protected);
        }
    }
    assert_eq!(count, 5 + e.custom_fields().len());
}
fn check_attachments(n: Node, e: &Entry) {
    let pool = child(child(n.document().root_element(), "Meta"), "Binaries");
    let bins: Vec<_> = n.children().filter(|x| x.has_tag_name("Binary")).collect();
    assert_eq!(bins.len(), e.attachments().len());
    for b in bins {
        let id = child(b, "Value").attribute("Ref").unwrap();
        let record = pool
            .children()
            .find(|x| x.attribute("ID") == Some(id))
            .unwrap();
        let data = STANDARD.decode(record.text().unwrap()).unwrap();
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(data.as_slice())
            .read_to_end(&mut out)
            .unwrap();
        assert!(
            e.attachments()
                .iter()
                .any(|x| x.name() == value(b, "Key") && x.data() == out)
        );
    }
}
fn check(db: &Database, original: bool) {
    let doc = Document::parse(XML).unwrap();
    let file = doc.root_element();
    let root = child(file, "Root");
    metadata(child(file, "Meta"), db, original);
    groups(child(root, "Group"), db.root(), original);
    let deleted = child(root, "DeletedObjects")
        .children()
        .filter(Node::is_element)
        .collect::<Vec<_>>();
    assert_eq!(db.deleted_objects().len(), 2);
    for (obj, n) in db.deleted_objects().iter().zip(deleted) {
        assert_eq!(obj.uuid, uuid(n, "UUID"));
        assert_eq!(obj.deletion_time, time(n, "DeletionTime"));
    }
}
#[test]
fn metadata_custom_icons_groups_entries_history_and_deleted_objects() {
    let db = import_xml(XML.as_bytes(), true).unwrap();
    check(&db, true);
    for kdf in formats() {
        let mut f = KdbxFile::new(db.clone());
        change_kdf(&mut f, kdf).unwrap();
        check(&save_and_open(f).database, false);
    }
}
#[test]
fn broken_xml_strict_and_repair() {
    for (name, strict, repair) in [
        ("BrokenNoGroupUuid", false, true),
        ("BrokenNoEntryUuid", false, true),
        ("BrokenNoRootGroup", false, false),
        ("BrokenTwoRoots", false, false),
        ("BrokenTwoRootGroups", false, false),
        ("BrokenGroupReference", true, true),
        ("BrokenDeletedObjects", false, true),
        ("BrokenDifferentEntryHistoryUuid", false, true),
        ("EmptyUuids", true, true),
    ] {
        let bytes = std::fs::read(format!(
            "{}/tests/fixtures/keepassxc/{name}.xml",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        assert_eq!(import_xml(&bytes, true).is_ok(), strict, "{name} strict");
        let result = import_xml(&bytes, false);
        assert_eq!(result.is_ok(), repair, "{name} repair");
        if let Ok(db) = result {
            assert!(!db.root().uuid().is_nil());
            if name == "BrokenDifferentEntryHistoryUuid" {
                let e = &db.root().entries()[0];
                assert!(!e.uuid().is_nil());
                assert_eq!(e.history().len(), 1);
                assert_eq!(e.history()[0].uuid(), e.uuid());
            }
        }
    }
}
#[test]
fn invalid_xml_characters() {
    let cases: &[(&[u16], &str)] = &[
        (&[2, 25, 0xfffe, 0xffff], ""),
        (
            &[9, 10, 32, 0xd7ff, 0xe000, 0xfffd],
            "\t\n \u{d7ff}\u{e000}\u{fffd}",
        ),
        (&[0xd801], ""),
        (&[49, 0xd801, 50], "12"),
        (&[0xd801, 0xd801], ""),
        (&[0xdc37], ""),
        (&[49, 0xdc37, 50], "12"),
        (&[0xdc37, 0xdc37], ""),
        (&[0xd801, 0xdc37], "\u{10437}"),
        (&[49, 0xd801, 0xdc37, 50], "1\u{10437}2"),
    ];
    let mut db = Database::new("Test".into());
    let mut e = Entry::new("Chars".into());
    for (i, (units, _)) in cases.iter().enumerate() {
        let s = char::decode_utf16(units.iter().copied())
            .flatten()
            .collect();
        e.set_custom_field(i.to_string(), s, false);
    }
    db.root_mut().entries_mut().push(e);
    for pool in [BinaryPool::Meta, BinaryPool::InnerHeader] {
        let out = write_database(&db, &[0; 32], Stream::Salsa20, false, pool, None).unwrap();
        let result = import_xml(&out.xml, true).unwrap();
        for (i, (_, expected)) in cases.iter().enumerate() {
            assert!(
                result.root().entries()[0].custom_fields()[&i.to_string()].as_str() == *expected,
                "case {i}"
            );
        }
    }
}
