use keepassxcr::{Credentials, Database, Entry, KdbxFile};
use papamo_sms::vault_backup::RecoveryKeys;
use uuid::Uuid;

#[test]
fn existing_psms_words_recover_a_vault_under_a_new_local_password() {
    let words = bip39::Mnemonic::from_entropy(&[42; 32])
        .unwrap()
        .to_string();
    let other = bip39::Mnemonic::from_entropy(&[11; 32])
        .unwrap()
        .to_string();
    let account = Uuid::new_v4();
    let legacy = bip39::Mnemonic::from_entropy(&[42; 16])
        .unwrap()
        .to_string();
    assert!(RecoveryKeys::from_phrase(&legacy, account).is_err());
    let keys = RecoveryKeys::from_phrase(&words, account).unwrap();
    let numbered: String = words
        .split_whitespace()
        .enumerate()
        .map(|(i, word)| format!("{:02}{word}", i + 1))
        .collect();
    let kit = RecoveryKeys::from_phrase(&numbered, account).unwrap();
    let mut file = KdbxFile::new(Database::new("Test".into()));
    file.database
        .root_mut()
        .entries_mut()
        .push(Entry::new("Sample".into()));
    let envelope = keys.seal(file, 1).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("restored.kdbx");
    let local = Credentials::password("local fixture");
    for invalid in [
        RecoveryKeys::from_phrase(&other, account).unwrap(),
        RecoveryKeys::from_phrase(&words, Uuid::new_v4()).unwrap(),
    ] {
        assert!(
            invalid
                .restore(&mut envelope.clone(), &path, &local)
                .is_err()
        );
    }
    let mut altered = envelope.clone();
    altered[15] = 2;
    assert!(kit.restore(&mut altered, &path, &local).is_err());
    assert!(!path.exists());
    kit.restore(&mut envelope.clone(), &path, &local).unwrap();
    assert!(
        KdbxFile::open(&path, &local)
            .unwrap()
            .database
            .entry_by_path(&[], "Sample")
            .is_some()
    );
    assert!(kit.restore(&mut envelope.clone(), &path, &local).is_err());
}
