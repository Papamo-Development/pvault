//! The fixture was written by the browser worker with an all-zero test entropy
//! and one generated login. It contains no user data. Only inspect structure.
use pvault_store::backup::RecoveryKeys;
use uuid::Uuid;

#[test]
fn desktop_opens_browser_backup_and_rejects_other_accounts() {
    let entropy = [0u8; 32];
    let words = bip39::Mnemonic::from_entropy(&entropy).unwrap().to_string();
    let subject = Uuid::parse_str("12345678-1234-4321-9876-123456789abc").unwrap();
    let envelope = include_bytes!("fixtures/web/synthetic.pvback");
    let keys = RecoveryKeys::from_phrase(&words, subject).unwrap();
    let file = keys.open(&mut envelope.to_vec()).unwrap();
    assert_eq!(file.database.root().entries().len(), 1);
    let other = RecoveryKeys::from_phrase(&words, Uuid::nil()).unwrap();
    assert!(other.open(&mut envelope.to_vec()).is_err());
    let mut modified = envelope.to_vec();
    modified[15] ^= 2;
    assert!(keys.open(&mut modified).is_err());
}
