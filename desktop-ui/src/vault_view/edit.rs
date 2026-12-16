use super::*;

fn update_login(
    file: &mut KdbxFile,
    id: Uuid,
    title: String,
    username: String,
    url: String,
    password: &str,
) -> Result<(), &'static str> {
    if title.trim().is_empty() {
        return Err("Enter a title.");
    }
    let limits = file.database.meta().history_limits();
    let entry = file
        .database
        .root_mut()
        .entry_by_uuid_mut(id)
        .ok_or("This entry is no longer available.")?;
    entry.begin_update(limits);
    entry.set_title(title);
    entry.set_username(username);
    entry.set_url(url.trim().to_owned());
    if !password.is_empty() {
        entry.set_password(password.to_owned().into());
    }
    Ok(())
}

impl Dashboard {
    pub(super) fn edit_login(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(v) = &self.vault.opened else {
            return;
        };
        let Some(row) = v.rows.get(i) else {
            return;
        };
        if !v.visible(i, false) {
            return;
        }
        let Some(entry) = v.file.database.root().entry_by_uuid(row.id) else {
            return;
        };
        let values = [
            (0, entry.title().to_owned()),
            (1, entry.username().to_owned()),
            (4, entry.url().to_owned()),
        ];
        self.vault.edit_id = Some(row.id);
        self.vault.editing = true;
        self.vault.adding_auth = false;
        self.reset_fields(w, cx);
        for (index, value) in values {
            self.vault.fields[index].update(cx, |input, cx| input.set_value(value, w, cx));
        }
        self.touch_vault();
        self.notice.clear();
        cx.notify();
    }
    pub(super) fn save_login(&mut self, id: Uuid, w: &mut Window, cx: &mut Context<Self>) {
        let Some(v) = &self.vault.opened else {
            return;
        };
        let field = |i: usize| self.vault.fields[i].read(cx).value().to_string();
        let password = Zeroizing::new(field(2));
        let mut file = v.file.clone();
        if let Err(message) = update_login(&mut file, id, field(0), field(1), field(4), &password) {
            self.notice = message.into();
            cx.notify();
            return;
        }
        match &v.source {
            Source::Local { .. } => self.save_local(file, w, cx),
            Source::Papamo(cloud) => {
                let cloud = cloud.clone();
                self.run_vault(w, cx, move || cloud.save_passwords(file));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Database, Entry, ExposeSecret, KdbxFile, update_login};
    use uuid::Uuid;
    #[test]
    fn editing_preserves_identity_fields_and_history() {
        let mut f = KdbxFile::new(Database::new("Example".into()));
        let mut e = Entry::new("Before".into());
        let id = e.uuid();
        let original = Uuid::new_v4().to_string();
        e.set_password(original.clone().into());
        e.set_custom_field("otp".into(), "fixture".into(), true);
        e.set_notes("Keep me".into());
        f.database.root_mut().entries_mut().push(e);
        update_login(
            &mut f,
            id,
            "After".into(),
            "demo".into(),
            "example.com".into(),
            "",
        )
        .unwrap();
        let e = f.database.root().entry_by_uuid(id).unwrap();
        assert!(e.title() == "After" && e.username() == "demo" && e.url() == "example.com");
        assert!(
            e.password().expose_secret() == &original
                && e.notes() == "Keep me"
                && e.protected_fields().contains("otp")
        );
        let next = Uuid::new_v4().to_string();
        update_login(
            &mut f,
            id,
            "After".into(),
            "demo".into(),
            "example.com".into(),
            &next,
        )
        .unwrap();
        let e = f.database.root().entry_by_uuid(id).unwrap();
        assert!(
            e.password().expose_secret() == &next
                && e.history().last().unwrap().password().expose_secret() == &original
        );
        assert_eq!(f.database.root().entries().len(), 1);
        assert!(
            update_login(
                &mut f,
                Uuid::new_v4(),
                "After".into(),
                String::new(),
                String::new(),
                ""
            )
            .is_err()
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("edited.kdbx");
        let creds = keepassxcr::Credentials::password(Uuid::new_v4().to_string());
        pvault_store::save_new(f, &creds, &path).unwrap();
        let reopened = KdbxFile::open(&path, &creds).unwrap();
        let saved = reopened.database.root().entry_by_uuid(id).unwrap();
        assert!(saved.password().expose_secret() == &next && saved.notes() == "Keep me");
        assert!(saved.history().last().unwrap().password().expose_secret() == &original);
    }
}
