use super::{Change, HostedBackup, Portable, RecoveryKeys, Session, Snapshot, runtime};
use crate::{archive, hosted_login::SyncGrant, recovery, relay, replies};
use keepassxcr::{Database, Entry, KdbxFile, zeroize::Zeroizing};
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
