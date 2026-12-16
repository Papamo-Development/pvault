use super::{OpenVault, make_entry};
use keepassxcr::{Credentials, Database, Entry, Group, KdbxFile};
use tempfile::tempdir;
use uuid::Uuid;

#[test]
fn save_copy_keeps_original_and_protects_authenticator() {
    let temp = tempdir().unwrap();
    let original = temp.path().join("original.kdbx");
    let copy = temp.path().join("copy.kdbx");
    let credentials = Credentials::password(Uuid::new_v4().to_string());
    let mut db = Database::new("Personal".into());
    let mut bin = Group::new("Trash".into());
    bin.entries_mut().push(Entry::new("Deleted".into()));
    db.meta_mut().set_recycle_bin(Some(bin.uuid()));
    db.root_mut().groups_mut().push(bin);
    db.root_mut().groups_mut().push(Group::new("Work".into()));
    pvault_store::save_new(KdbxFile::new(db), &credentials, &original).unwrap();
    let source = OpenVault::load(original.clone(), credentials.clone()).unwrap();
    assert!(source.rows.is_empty());
    assert_eq!(source.folders.len(), 2);
    let mut changed = source.file.clone();
    let uri =
        "otpauth://totp/Example%3Auser?secret=JBSWY3DPEHPK3PXP&algorithm=SHA256&digits=8&period=45";
    let entry = make_entry(String::new(), String::new(), "", uri, true).unwrap();
    changed
        .database
        .root_mut()
        .group_by_uuid_mut(source.folders[1].id)
        .unwrap()
        .entries_mut()
        .push(entry);
    let before = std::fs::read(&original).unwrap();
    assert!(pvault_store::save_new(changed.clone(), &credentials, &original).is_err());
    assert!(std::fs::read(&original).unwrap() == before);
    pvault_store::save_new(changed, &credentials, &copy).unwrap();
    let reopened = OpenVault::load(copy, credentials).unwrap();
    assert_eq!(reopened.rows.len(), 1);
    assert_eq!(reopened.folders[1].range, 0..1);
    let row = &reopened.rows[0];
    assert!(row.title == "Example" && row.user == "user");
    let account = row.account.as_ref().unwrap();
    assert!(account.algorithm == "SHA-256" && account.period == 45 && account.code(1).len() == 8);
    let entry = reopened.file.database.root().entry_by_uuid(row.id).unwrap();
    assert!(entry.protected_fields().contains("otp"));
    assert!(entry.custom_fields()["otp"].as_str() == uri);
}

#[test]
fn authenticator_requires_valid_link() {
    assert!(make_entry("Example".into(), String::new(), "placeholder", "", true).is_err());
    assert!(make_entry(String::new(), String::new(), "", "invalid", true).is_err());
}

#[test]
fn recent_vault_tracks_only_successful_choices_and_handles_moved_files() {
    use super::onboarding::{recent, remember};
    let db = rusqlite::Connection::open_in_memory().unwrap();
    assert!(recent(&db).is_none());
    let dir = tempdir().unwrap();
    let path = dir.path().join("first.kdbx");
    std::fs::write(&path, []).unwrap();
    remember(&db, &path).unwrap();
    assert!(recent(&db).as_ref() == Some(&path));
    let copy = dir.path().join("copy.kdbx");
    std::fs::rename(&path, &copy).unwrap();
    assert!(recent(&db).is_none());
    remember(&db, &copy).unwrap();
    assert!(recent(&db) == Some(copy));
}

#[test]
fn one_unlock_reopens_only_the_linked_archive() {
    use super::onboarding::{archive_entry, linked_key};
    let dir = tempdir().unwrap();
    let path = dir.path().join("linked.kdbx");
    let credentials = Credentials::password(Uuid::new_v4().to_string());
    let key = Uuid::new_v4().simple().to_string();
    let other = Uuid::new_v4().simple().to_string();
    let (_, message) = crate::replies::sent_copy(&key, "example", "fixture").unwrap();
    let body = message["body"].as_str().unwrap();
    let valid = |candidate: &str| crate::archive::decrypt(candidate, body).is_some();
    let mut file = KdbxFile::new(Database::new("Personal".into()));
    assert!(linked_key(&file, valid).is_none());
    file.database
        .root_mut()
        .entries_mut()
        .push(archive_entry(&other));
    assert!(linked_key(&file, valid).is_none());
    file.database
        .root_mut()
        .entries_mut()
        .push(archive_entry(&key));
    pvault_store::save_new(file, &credentials, &path).unwrap();
    assert!(
        !std::fs::read(&path)
            .unwrap()
            .windows(key.len())
            .any(|bytes| bytes == key.as_bytes())
    );
    let opened = OpenVault::load(path, credentials).unwrap();
    assert!(linked_key(&opened.file, valid).as_deref() == Some(key.as_str()));
    assert!(linked_key(&opened.file, |_| false).is_none());
}

#[test]
fn in_place_save_advances_revision_and_rejects_stale_edits() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("same.kdbx");
    let credentials = Credentials::password(Uuid::new_v4().to_string());
    let file = KdbxFile::new(Database::new("Local".into()));
    pvault_store::save_new(file, &credentials, &path).unwrap();
    let (original, mut file) = pvault_store::LocalVault::open(&path, &credentials).unwrap();
    let entry = Entry::new("First".into());
    let id = entry.uuid();
    file.database.root_mut().entries_mut().push(entry);
    let (current, mut file) = original.save(file, &credentials).unwrap();
    let after = std::fs::read(&path).unwrap();
    assert!(original.save(file.clone(), &credentials).is_err());
    assert!(std::fs::read(&path).unwrap() == after);
    file.database
        .root_mut()
        .entry_by_uuid_mut(id)
        .unwrap()
        .set_title("Second".into());
    let (latest, _) = current.save(file, &credentials).unwrap();
    assert!(latest.path() == path.canonicalize().unwrap());
    let reopened = KdbxFile::open(&path, &credentials).unwrap();
    assert!(reopened.database.root().entry_by_uuid(id).unwrap().title() == "Second");
    let backup = dir.path().join("same.kdbx.pvault.bak");
    assert!(std::fs::read(&backup).unwrap() == after);
    let new = Credentials::password(Uuid::new_v4().to_string());
    assert!(latest.change_password(&new, &credentials).is_err());
    latest.change_password(&credentials, &new).unwrap();
    for target in [&path, &backup] {
        assert!(KdbxFile::open(target, &credentials).is_err());
        assert!(
            KdbxFile::open(target, &new)
                .unwrap()
                .database
                .root()
                .entry_by_uuid(id)
                .is_some()
        );
    }
}

#[test]
fn failed_publish_keeps_the_last_readable_vault() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("protected.kdbx");
    let credentials = Credentials::password(Uuid::new_v4().to_string());
    pvault_store::save_new(
        KdbxFile::new(Database::new("Local".into())),
        &credentials,
        &path,
    )
    .unwrap();
    let (local, file) = pvault_store::LocalVault::open(&path, &credentials).unwrap();
    let before = std::fs::read(&path).unwrap();
    let lock = std::fs::File::options()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    lock.try_lock().unwrap();
    assert!(local.save(file.clone(), &credentials).is_err());
    drop(lock);
    assert!(std::fs::read(&path).unwrap() == before);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    let moved = dir.path().join("moved.kdbx");
    std::fs::rename(&path, &moved).unwrap();
    assert!(local.save(file, &credentials).is_err());
    assert!(!path.exists() && KdbxFile::open(moved, &credentials).is_ok());
}

#[test]
fn key_file_is_required_after_password_rotation() {
    use super::local_keys::local_credentials;
    let dir = tempdir().unwrap();
    let path = dir.path().join("composite.kdbx");
    let key = dir.path().join("fixture.key");
    std::fs::write(&key, Uuid::new_v4().simple().to_string()).unwrap();
    let factor = keepassxcr::crypto::KeyFile::load(&key).unwrap();
    let old = local_credentials(&Uuid::new_v4().to_string(), Some(factor.clone()));
    let password = Uuid::new_v4().to_string();
    let new = local_credentials(&password, Some(factor));
    pvault_store::save_new(KdbxFile::new(Database::new("Root".into())), &old, &path).unwrap();
    let (local, _) = pvault_store::LocalVault::open(&path, &old).unwrap();
    local.change_password(&old, &new).unwrap();
    assert!(KdbxFile::open(&path, &Credentials::password(password)).is_err());
    assert!(KdbxFile::open(&path, &new).is_ok());
}
#[test]
fn scoped_search_ignores_secrets_unless_explicit() {
    use super::search::Query;
    let dir = tempdir().unwrap();
    let path = dir.path().join("search.kdbx");
    let mut db = Database::new("Root".into());
    let mut e = Entry::new("Example Site".into());
    e.set_tags("work;mail");
    e.set_notes("two words".into());
    e.times_mut().expires = true;
    e.times_mut().expiry = keepassxcr::model::Timestamp::from_secs(1);
    let value = Uuid::new_v4().to_string();
    e.set_password(value.clone().into());
    db.root_mut().entries_mut().push(e);
    let creds = Credentials::password(Uuid::new_v4().to_string());
    pvault_store::save_new(KdbxFile::new(db), &creds, &path).unwrap();
    let v = OpenVault::load(path, creds).unwrap();
    let matches = |q: &str| Query::parse(q).matches(&v, 0);
    assert!(matches("tag:work is:expired -user:bob notes:\"two words\""));
    assert!(matches("t:example*") && !matches("title:+example"));
    assert!(!matches(&value) && matches(&format!("pw:{value}")));
    assert!(!matches("title:*["));
}
