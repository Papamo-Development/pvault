//! One foreground session. A KDBX password is never used as an SMS key.
use super::*;
use keepassxcr::zeroize::Zeroize;

use pvault_store::manage::ARCHIVE_FIELD;

pub(super) fn remember(db: &Connection, path: &std::path::Path) -> rusqlite::Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS desktop_vault(id INTEGER PRIMARY KEY CHECK(id=1), path TEXT NOT NULL, defer_link INTEGER NOT NULL DEFAULT 0)")?;
    db.execute(
        "INSERT OR REPLACE INTO desktop_vault(id,path) VALUES(1,?1)",
        [path
            .to_str()
            .ok_or(rusqlite::Error::InvalidPath(path.to_owned()))?],
    )?;
    Ok(())
}

pub(super) fn recent(db: &Connection) -> Option<PathBuf> {
    let path: String = db
        .query_row("SELECT path FROM desktop_vault WHERE id=1", [], |row| {
            row.get(0)
        })
        .ok()?;
    Some(PathBuf::from(path)).filter(|path| path.is_file())
}

fn link_deferred(db: &Connection, path: &std::path::Path) -> bool {
    recent(db).as_deref() == Some(path)
        && db
            .query_row("SELECT defer_link FROM desktop_vault WHERE id=1", [], |r| {
                r.get::<_, bool>(0)
            })
            .unwrap_or(false)
}

pub(super) fn archive_entry(key: &str) -> Entry {
    let mut entry = Entry::new("pVault Messages".into());
    entry.set_custom_field(ARCHIVE_FIELD.into(), key.into(), true);
    entry
}

pub(super) fn linked_key(file: &KdbxFile, valid: impl Fn(&str) -> bool) -> Option<String> {
    file.database
        .root()
        .entries()
        .iter()
        .filter(|entry| entry.protected_fields().contains(ARCHIVE_FIELD))
        .filter_map(|entry| entry.custom_fields().get(ARCHIVE_FIELD))
        .find(|key| recovery::aes_key_bytes(key).is_some() && valid(key))
        .map(|key| key.to_string())
}

impl Dashboard {
    pub(crate) fn start_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.screen != Screen::Settings {
            self.screen = Screen::Passwords;
        }
        if let Some(path) = recent(&self.db) {
            self.vault.path = Some(path);
            self.vault_inputs(window, cx);
            self.vault.fields[2].update(cx, |i, cx| i.focus(window, cx));
        }
    }
    pub(crate) fn cancel_login(&mut self, cx: &mut Context<Self>) {
        self.vault.epoch += 1;
        self.end_desktop_login(cx);
        self.notice.clear();
        cx.notify();
    }
    pub(crate) fn vault_notice_visible(&self) -> bool {
        !self.has_open_vault() || self.unlock_box
    }
    pub(crate) fn needs_archive_connection(&self) -> bool {
        self.session_key.is_none()
            && (self.hosted.is_some()
                || self.pending_hosted.is_some()
                || self
                    .threads
                    .iter()
                    .any(|t| t.items.iter().any(|m| m.locked && !m.pgp)))
    }
    pub(crate) fn archive_matches(&self, key: &str) -> bool {
        if let Some(hosted) = &self.hosted {
            return hosted.key() == key;
        }
        self.sample_ciphertext()
            .is_some_and(|body| archive::decrypt(key, &body).is_some())
    }
    pub(crate) fn has_open_vault(&self) -> bool {
        self.vault.opened.is_some()
    }
    pub(crate) fn workspace_open(&self) -> bool {
        self.vault.opened.is_some() && !self.unlock_box && !self.vault.busy
    }
    pub(crate) fn vault_epoch(&self) -> u64 {
        self.vault.epoch
    }
    pub(crate) fn touch_vault(&mut self) {
        self.vault.last_used = Some(Instant::now());
    }

    pub(super) fn lock_app(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for field in [
            &self.key,
            &self.form.credential,
            &self.reply,
            &self.new_to,
            &self.search,
            &self.relay_words,
            &self.relay_token,
            &self.hook_token,
        ]
        .into_iter()
        .chain(self.card_fields.iter())
        {
            field.update(cx, |i, cx| i.set_value("", window, cx));
        }
        if self.in_cloud() {
            self.hosted = None;
            self.external_page = None;
        }
        self.end_desktop_login(cx);
        self.photos.borrow_mut().clear();
        self.session_key.zeroize();
        self.session_key = None;
        self.pending_hosted = None;
        self.unlock_box = false;
        self.threads.clear();
        self.cards.clear();
        self.hosted_cards.clear();
        self.hosted_chats.clear();
        self.hosted_seen = None;
        self.selected = None;
        self.composing = false;
        self.card_open = false;
        self.lock_vault(cx);
        self.start_vault(window, cx);
    }
    fn sample_ciphertext(&self) -> Option<String> {
        if self.external {
            let (_, _, rows) = self.external_page.as_ref()?;
            return rows
                .iter()
                .find(|r| r.provider == "papamo:encrypted:v1")
                .map(|r| r.body.clone());
        }
        self.db.query_row("SELECT body FROM messages WHERE sender='papamo:encrypted:v1' ORDER BY rowid DESC LIMIT 1",[],|row|row.get(0)).ok()
    }
    fn rekey_icons(&self, vault: &OpenVault, path: &std::path::Path) {
        if let Some(previous) = &self.vault.opened
            && let Source::Local { local: old, .. } = &previous.source
            && old.path() == path
        {
            previous.icons.carry_forward(&self.db, &vault.icons);
        }
    }
    pub(super) fn enter_vault(&mut self, vault: OpenVault, w: &mut Window, cx: &mut Context<Self>) {
        let Source::Local { local, .. } = &vault.source else {
            self.enter_cloud(vault, w, cx);
            return;
        };
        let path = local.path();
        self.rekey_icons(&vault, path);
        let first = !self.has_open_vault();
        let sample = self.sample_ciphertext();
        let key = linked_key(&vault.file, |key| match &self.hosted {
            Some(hosted) => hosted.key() == key,
            None => sample
                .as_ref()
                .is_some_and(|body| archive::decrypt(key, body).is_some()),
        });
        let deferred = link_deferred(&self.db, path);
        let remembered = deferred || remember(&self.db, path).is_ok();
        let parked = std::mem::take(&mut self.vault.parked);
        self.lock_vault(cx);
        self.vault.parked = parked;
        self.vault_inputs(w, cx);
        self.vault.opened = Some(vault);
        self.touch_vault();
        if first {
            self.session_key = key;
            self.unlock_box = !deferred
                && self.session_key.is_none()
                && (self.hosted.is_some() || sample.is_some());
        } else {
            self.unlock_box = false;
        }
        self.refresh();
        if !remembered {
            self.notice = "Vault opened. Its location could not be remembered.".into();
        }
    }
    pub(crate) fn restore_external_archive(&mut self) {
        if !self.external || self.session_key.is_some() || self.pending_hosted.is_some() {
            return;
        }
        let Some(vault) = self.vault.opened.as_ref() else {
            return;
        };
        let Some(body) = self.sample_ciphertext() else {
            return;
        };
        self.session_key = linked_key(&vault.file, |k| archive::decrypt(k, &body).is_some());
    }

    pub(crate) fn archive_step(&self, cx: &mut Context<Self>) -> Div {
        let ready = self.session_key.is_some() && self.pending_hosted.is_none();
        let mut form = div()
            .v_flex()
            .w_full()
            .max_w(px(450.))
            .p_5()
            .gap_3()
            .child(self.heading(if ready {
                "Remember Messages?"
            } else {
                "Connect Messages"
            }));
        if ready {
            form=form.child(self.caption("Save your archive key in a protected entry in a new vault copy. Anyone who unlocks that copy can read your encrypted archive."))
                .child(Button::new("link-archive").primary().label("Save linked copy…")
                    .on_click(cx.listener(|s,_,w,cx|s.link_archive(w,cx))));
        } else {
            form=form.child(self.caption("Use your existing recovery words or kit once. You can then link Messages to this vault."))
                .child(Input::new(&self.key))
                .child(div().h_flex().flex_wrap().gap_2()
                    .child(Button::new("verify-archive").primary().label("Continue").on_click(cx.listener(|s,_,w,cx|s.unlock(w,cx))))
                    .child(Button::new("unlock-kit").label("Open recovery kit…").on_click(cx.listener(|s,_,w,cx|s.unlock_with_kit(w,cx)))));
        }
        form = form.child(
            Button::new("skip-link")
                .ghost()
                .label(if ready {
                    "Use for this session only"
                } else {
                    "Set up later"
                })
                .on_click(cx.listener(|s, _, w, cx| {
                    s.key.update(cx, |i, cx| i.set_value("", w, cx));
                    if s.session_key.is_none() {
                        let _ =
                            s.db.execute("UPDATE desktop_vault SET defer_link=1 WHERE id=1", []);
                    }
                    s.unlock_box = false;
                    s.notice.clear();
                    s.vault.epoch += 1;
                    cx.notify();
                })),
        );
        div()
            .size_full()
            .v_flex()
            .items_center()
            .justify_center()
            .gap_2()
            .child(form)
            .child(
                Button::new("lock-onboarding")
                    .ghost()
                    .label("Lock pVault")
                    .on_click(cx.listener(|s, _, w, cx| s.lock_app(w, cx))),
            )
    }
    fn link_archive(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(vault), Some(key)) = (&self.vault.opened, &self.session_key) else {
            return;
        };
        let mut file = vault.file.clone();
        file.database
            .root_mut()
            .entries_mut()
            .push(archive_entry(key));
        if let Source::Local { credentials, .. } = &vault.source {
            self.save_copy(file, credentials.clone(), w, cx);
        }
    }
}
