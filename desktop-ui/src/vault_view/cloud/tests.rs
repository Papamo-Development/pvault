use super::{Change, HostedBackup, Portable, RecoveryKeys, Session, Snapshot, runtime};
use crate::{archive, hosted_login::SyncGrant, recovery, relay, replies};
use keepassxcr::{Database, Entry, Group, KdbxFile, zeroize::Zeroizing};
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

fn subject() -> Uuid {
    Uuid::parse_str("bca174a5-0723-4392-a369-9db8ca3bdc01").unwrap()
}
fn grant(subject: Uuid) -> SyncGrant {
    SyncGrant {
        subject,
        authenticator: Zeroizing::new(String::new()),
    }
}
fn words() -> String {
    recovery::Mnemonic::from_entropy(&[42; 32])
        .unwrap()
        .to_string()
}
fn items() -> serde_json::Value {
    // Produced by pAutofill extension/vault.js using the same synthetic kit.
    json!({"revision":4,"limit":5,"items":[include_str!("portable.fixture").trim()]})
}
fn session() -> Arc<Session> {
    let sms = recovery::key_from_backup(&words()).unwrap();
    Arc::new(Session {
        subject: subject(),
        token: Zeroizing::new(String::new()),
        keys: RecoveryKeys::from_phrase(&words(), subject()).unwrap(),
        backup: HostedBackup::connect("https://example.invalid/password-vault", None).unwrap(),
        portable: Portable::new(&sms, grant(subject())).unwrap(),
        inbox: Arc::new(relay::Relay::fixture(sms)),
    })
}
#[test]
fn single_kit_opens_three_surfaces_and_rejects_stale_password_writes() {
    let a = session();
    let (_, message) = replies::sent_copy(a.inbox.key(), "fixture", "fixture").unwrap();
    let mut file = KdbxFile::new(Database::new("Personal".into()));
    let mut entry = Entry::new("Login".into());
    entry.set_password(Uuid::new_v4().to_string().into());
    entry
        .attachments_mut()
        .push(keepassxcr::model::Attachment::new(
            "sample.bin".into(),
            vec![4, 8, 15, 16],
        ));
    file.database.root_mut().entries_mut().push(entry);
    let envelope = a.keys.seal(file, 2).unwrap();
    let b = session();
    assert!(archive::decrypt(b.inbox.key(), message["body"].as_str().unwrap()).is_some());
    let snapshot = Snapshot {
        subject: subject(),
        revision: 2,
        envelope,
    };
    let rows = b.portable.decode(items()).unwrap();
    let db = runtime()
        .unwrap()
        .block_on(b.apply(None, Change::Refresh, snapshot, rows))
        .unwrap();
    assert_eq!(db.rows.len(), 2);
    assert!(db.visible(0, false) && !db.visible(1, false) && db.visible(1, true));
    assert!(db.file.database.root().entries()[0].attachments()[0].data() == [4, 8, 15, 16]);
    let account = db.rows[1].account.as_ref().unwrap();
    assert!(account.algorithm == "SHA-256" && account.period == 45);
    let cloud = db.cloud().unwrap();
    assert!(!cloud.needs_update(2, 4, &Change::Refresh).unwrap());
    assert!(cloud.needs_update(1, 4, &Change::Refresh).is_err());
    let stale = Snapshot {
        subject: subject(),
        revision: 3,
        envelope: vec![],
    };
    let change = Change::Password(Box::new(db.file.clone()));
    let result = runtime().unwrap().block_on(b.apply(
        Some(cloud),
        change,
        stale,
        b.portable.decode(items()).unwrap(),
    ));
    assert!(matches!(result, Err(super::CHANGED)));
}

#[test]
fn linked_messages_key_is_read_hidden_and_kept() {
    let old = "0123456789abcdef0123456789abcdef";
    let mut db = Database::new("Personal".into());
    assert!(super::linked_key(&db, subject()).unwrap().is_none());
    let link = |account: Uuid, key: &str| {
        let mut entry = Entry::new("pVault messages key".into());
        entry.set_url(super::link_mark(account));
        entry.set_password(key.to_owned().into());
        entry
    };
    // Another account's link, and one in the recycle bin, are not this account's key.
    let mut bin = Group::new("Recycle Bin".into());
    bin.entries_mut().push(link(subject(), "deleted"));
    db.meta_mut().set_recycle_bin(Some(bin.uuid()));
    db.root_mut().groups_mut().push(bin);
    db.root_mut().entries_mut().push(link(Uuid::new_v4(), old));
    assert!(super::linked_key(&db, subject()).unwrap().is_none());
    db.root_mut().entries_mut().clear();

    db.root_mut().entries_mut().push(link(subject(), old));
    let mut login = Entry::new("Login".into());
    login.set_password("sample".to_owned().into());
    db.root_mut().entries_mut().push(login);
    assert_eq!(
        super::linked_key(&db, subject()).unwrap().unwrap().as_str(),
        old
    );

    // The entry survives the encrypted round trip, stays out of the lists and stays in the file.
    let session = session();
    let envelope = session.keys.seal(KdbxFile::new(db), 1).unwrap();
    let mut snapshot = Snapshot {
        subject: subject(),
        revision: 1,
        envelope,
    };
    let file = super::open_backup(&session.keys, &mut snapshot).unwrap();
    let vault = session
        .workspace(file, 1, session.portable.decode(items()).unwrap())
        .unwrap();
    assert!(vault.rows.iter().all(|r| r.title != "pVault messages key"));
    let root = &vault.folders[0].range;
    assert_eq!((root.start, root.end), (0, vault.rows.len()));
    assert_eq!(vault.rows[vault.folders[1].range.clone()].len(), 1);
    assert_eq!(
        super::linked_key(&vault.file.database, subject())
            .unwrap()
            .unwrap()
            .as_str(),
        old
    );
}

#[test]
fn rejects_foreign_duplicate_or_damaged_authenticators() {
    let sms = recovery::key_from_backup(&words()).unwrap();
    let other = Portable::new(&sms, grant(Uuid::new_v4())).unwrap();
    assert!(other.decode(items()).is_err());
    let client = Portable::new(&sms, grant(subject())).unwrap();
    let malformed = json!({"revision":0,"limit":5,"items":false});
    assert!(client.decode(malformed).is_err());
    let mut duplicate = items();
    duplicate["items"]
        .as_array_mut()
        .unwrap()
        .push(items()["items"][0].clone());
    assert!(client.decode(duplicate).is_err());
    let mut damaged = items();
    damaged["items"][0] = json!("AA==");
    assert!(client.decode(damaged).is_err());
}
