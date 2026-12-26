use super::*;

const INTERVAL: Duration = Duration::from_secs(60);

impl Dashboard {
    pub(crate) fn awaiting_cloud_kit(&self) -> bool {
        !self.has_open_vault() && self.signed_in()
    }
    pub(crate) fn local_external(&self) -> bool {
        self.external && !self.in_cloud()
    }
    pub(crate) fn accepts_external_page(&self, page: i64, starred: bool) -> bool {
        self.local_external() && self.page == page && self.starred == starred
    }
    pub(crate) fn in_cloud(&self) -> bool {
        self.vault
            .opened
            .as_ref()
            .and_then(OpenVault::cloud)
            .is_some()
    }
    pub(super) fn cloud_unlock_view(&self, cx: &mut Context<Self>) -> Div {
        div()
            .v_flex()
            .size_full()
            .justify_center()
            .items_center()
            .child(
                div()
                    .v_flex()
                    .max_w(px(452.))
                    .w_full()
                    .p_5()
                    .gap_3()
                    .child(img(self.logo.clone()).size(px(46.)))
                    .child(self.heading("Unlock your Papamo account"))
                    .child(self.papamo_choice(cx))
                    .child(self.caption("Enter your 24 recovery words. They stay on this device."))
                    .child(Input::new(&self.key))
                    .child(
                        div()
                            .h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                Button::new("unlock-sync")
                                    .primary()
                                    .label("Unlock and sync")
                                    .on_click(cx.listener(|s, _, w, cx| {
                                        let words =
                                            Zeroizing::new(s.key.read(cx).value().to_string());
                                        s.unlock_cloud(words, w, cx);
                                    })),
                            )
                            .child(
                                Button::new("cloud-kit")
                                    .label("Open recovery kit…")
                                    .on_click(cx.listener(|s, _, w, cx| s.unlock_with_kit(w, cx))),
                            ),
                    ),
            )
    }
    pub(crate) fn unlock_cloud(
        &mut self,
        words: Zeroizing<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(account) = self.papamo_account() else {
            return;
        };
        let Some(grant) = account.sync.clone() else {
            return;
        };
        let token = Zeroizing::new(account.token.clone());
        self.key.update(cx, |i, cx| i.set_value("", w, cx));
        self.run_vault(w, cx, move || cloud::unlock(words, token, grant));
    }
    pub(super) fn enter_cloud(
        &mut self,
        mut vault: OpenVault,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cloud) = vault.cloud() else {
            return;
        };
        if !self.in_cloud() {
            self.screen = Screen::Passwords;
            self.page = 0;
            self.starred = false;
            self.selected = None;
            self.external_page = None;
            self.hosted_cards.clear();
            self.hosted_chats.clear();
            self.threads.clear();
            self.cards.clear();
            self.photos.borrow_mut().clear();
        }
        self.hosted = Some(cloud.session.inbox.clone());
        self.session_key = Some(cloud.session.inbox.key().to_owned());
        self.hosted_seen = None;
        self.unlock_box = false;
        self.lock_vault(cx);
        self.vault_inputs(w, cx);
        vault.prepare_health(&self.db);
        self.vault.opened = Some(vault);
        self.vault.sync_due = Some(Instant::now() + INTERVAL);
        self.touch_vault();
        self.refresh();
        cx.notify();
    }
    pub(super) fn sync_controls(&self, cx: &mut Context<Self>) -> Div {
        let base = div().v_flex().gap_2().p_3();
        if !self.in_cloud() {
            return base.child(
                button("files", "Open vault…")
                    .ghost()
                    .on_click(cx.listener(|s, _, w, cx| s.choose_vault(w, cx))),
            );
        }
        base.child(self.caption(if self.vault.syncing {
            "Syncing…"
        } else if self.vault.sync_error.is_some() {
            "Sync paused"
        } else {
            "Papamo sync"
        }))
        .child(
            Button::new("sync-now")
                .label("Sync now")
                .disabled(self.vault.syncing)
                .on_click(cx.listener(|s, _, _, cx| s.sync_cloud(cx))),
        )
    }
    pub(super) fn poll_cloud(&mut self, cx: &mut Context<Self>) {
        if self.vault.sync_due.is_some_and(|t| t <= Instant::now()) {
            self.sync_cloud(cx);
        }
    }
    fn sync_cloud(&mut self, cx: &mut Context<Self>) {
        if self.vault.busy || self.vault.editing || self.vault.panel.is_some() || self.vault.syncing
        {
            return;
        }
        let Some(cloud) = self
            .vault
            .opened
            .as_ref()
            .and_then(OpenVault::cloud)
            .cloned()
        else {
            return;
        };
        self.vault.syncing = true;
        self.hosted_seen = None;
        let epoch = self.vault_epoch();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { cloud.sync(cloud::Change::Refresh) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if epoch != s.vault_epoch() {
                    return;
                }
                s.vault.syncing = false;
                s.vault.sync_due = Some(Instant::now() + INTERVAL);
                if !s.vault.busy && !s.vault.editing && s.vault.panel.is_none() {
                    s.apply_sync(result);
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn apply_sync(&mut self, result: Result<Option<OpenVault>, &'static str>) {
        if self.vault.sync_error.take() == Some(self.notice.as_str()) {
            self.notice.clear();
        }
        match result {
            Ok(Some(mut vault)) => {
                vault.prepare_health(&self.db);
                self.vault.health_open = false;
                self.vault.opened = Some(vault);
                self.vault.selected = None;
                self.vault.folder = 0;
                if let Some(copy) = self.vault.copied.as_mut() {
                    copy.row = usize::MAX;
                }
            }
            Ok(None) => {}
            Err(error) => {
                self.vault.sync_error = Some(error);
                self.notice = error.into();
            }
        }
    }
}
