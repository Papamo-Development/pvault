use keepassxcr::{Credentials, Database, KdbxFile};
use papamo_sms::{authenticator_import::read_export, vault::save_new};
use std::fs;

#[test]
fn imported_setup_link_is_a_protected_field_after_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("export.txt");
    // Synthetic test material only. Assertions must not print field contents.
    let uri = format!(
        "otpauth://totp/Work%20%2B%20Test?secret={}&algorithm=SHA512&digits=8&period=90",
        "A".repeat(32)
    );
    fs::write(&path, format!("{uri}\r\n")).unwrap();
    let mut file = KdbxFile::new(Database::new("Test".into()));
    file.database
        .root_mut()
        .entries_mut()
        .push(read_export(&path).unwrap());
    let output = dir.path().join("copy.kdbx");
    save_new(file, &Credentials::password("test"), &output).unwrap();
    let mut saved = fs::File::open(output).unwrap();
    let db = keepass::Database::open(
        &mut saved,
        keepass::DatabaseKey::new().with_password("test"),
    )
    .unwrap();
    let root = db.root();
    let entry = root.entries().next().unwrap();
    assert!(entry.get_title() == Some("Work + Test"));
    assert!(entry.fields["otp"].is_protected());
    assert!(entry.get("otp") == Some(uri.as_str()));
}

#[test]
fn ambiguous_or_invalid_exports_fail_without_echoing_input() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("export.txt");
    let uri = format!(
        "otpauth://totp/Test?secret={}&algorithm=SHA256&digits=7&period=60",
        "A".repeat(32)
    );
    for bad in [
        format!("{uri}\n{uri}\n"),
        format!("{uri}&period=30"),
        uri.replace("digits=7", "digits=5"),
        uri.replace("Test?", "%0A?"),
        uri.replace("secret=A", "secret=!"),
    ] {
        fs::write(&path, bad).unwrap();
        assert!(matches!(
            read_export(&path),
            Err("select one account and export it as pAutofill Setup links (.txt)")
        ));
    }
}
