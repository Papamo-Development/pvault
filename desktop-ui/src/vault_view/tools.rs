use super::*;
mod files;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Panel {
    Vault,
    Group,
    Bin,
    Entry(Uuid),
    Move(Item),
    Confirm(Item),
    Password,
    Merge(usize),
    Version(Uuid, usize),
}

fn row() -> Div {
    div().h_flex().gap_2().items_center().flex_wrap()
}
fn section() -> Div {
    div().v_flex().gap_2().py_2()
}
fn selected(v: &OpenVault, index: usize) -> Uuid {
    v.folders[index].id
}
fn entry(v: &OpenVault, id: Uuid) -> Option<&Entry> {
    v.file.database.root().entry_by_uuid(id)
}
impl Dashboard {
    pub(super) fn panel_button(
        &self,
        key: &'static str,
        label: &'static str,
        panel: Panel,
        cx: &mut Context<Self>,
    ) -> Button {
        button(key, label).on_click(cx.listener(move |s, _, w, cx| s.set_panel(Some(panel), w, cx)))
    }
    pub(super) fn set_panel(
        &mut self,
        panel: Option<Panel>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.vault.panel = panel;
        self.reset_fields(w, cx);
        self.notice.clear();
        self.touch_vault();
        cx.notify();
    }
    pub(super) fn apply_change(&mut self, change: Change, w: &mut Window, cx: &mut Context<Self>) {
        let Some(v) = &self.vault.opened else { return };
        if self.vault.busy {
            return;
        }
        if let Some(draft) = &mut self.vault.draft {
            match change.edit_draft(draft) {
                Ok(()) => {
                    for index in [10, 11] {
                        self.vault.fields[index].update(cx, |f, cx| f.set_value("", w, cx));
                    }
                    self.notice.clear();
                }
                Err(message) => self.notice = message.into(),
            }
            self.touch_vault();
            cx.notify();
            return;
        }
        let mut file = v.file.clone();
        match change.apply(&mut file.database, v.cloud().map(|c| c.group)) {
            Ok(id) => {
                self.vault.pending_selection = Some(id);
                self.commit_file(file, w, cx);
            }
            Err(msg) => {
                self.notice = msg.into();
                cx.notify();
            }
        }
    }
    pub(super) fn tools_view(&self, v: &OpenVault, panel: Panel, cx: &mut Context<Self>) -> Div {
        let (title, body) = match panel {
            Panel::Merge(i) => ("Merge local vaults", self.merge_tools(v, i, cx)),
            Panel::Vault => ("Vault", self.database_tools(v, cx)),
            Panel::Group => ("Groups", self.group_tools(v, cx)),
            Panel::Bin => ("Recycle bin", self.bin_tools(v, cx)),
            Panel::Entry(_) => unreachable!("inline preview"),
            Panel::Move(item) => ("Move to group", self.targets(v, item, cx)),
            Panel::Confirm(item) => ("Delete", self.confirm(v, item, cx)),
            Panel::Password => ("Change master password", self.password_tools(cx)),
            Panel::Version(id, i) => ("Previous version", self.version(v, id, i, cx)),
        };
        div().size_full().child(
            div()
                .id("vault-tools")
                .size_full()
                .overflow_y_scroll()
                .child(
                    div()
                        .v_flex()
                        .p_5()
                        .gap_3()
                        .max_w(px(820.))
                        .child(
                            row()
                                .child(
                                    button("tools-back", "Back").ghost().on_click(
                                        cx.listener(|s, _, w, cx| s.set_panel(None, w, cx)),
                                    ),
                                )
                                .child(self.heading(title)),
                        )
                        .child(body),
                ),
        )
    }
    fn group_tools(&self, v: &OpenVault, cx: &mut Context<Self>) -> Div {
        let id = selected(v, self.vault.folder);
        let mut actions = row();
        for (key, label, create) in [
            ("sub", "Create subgroup", true),
            ("rename", "Rename group", false),
        ] {
            actions =
                actions.child(button(key, label).on_click(cx.listener(move |s, _, w, cx| {
                    let name = s.vault.fields[0].read(cx).value().to_string();
                    s.apply_change(
                        if create {
                            Change::Create(id, name)
                        } else {
                            Change::Rename(id, name)
                        },
                        w,
                        cx,
                    )
                })));
        }
        if id != v.file.database.root().uuid() {
            actions = actions
                .child(self.panel_button("move-group", "Move…", Panel::Move(Item::Folder(id)), cx))
                .child(self.panel_button(
                    "delete-group",
                    "Delete group…",
                    Panel::Confirm(Item::Folder(id)),
                    cx,
                ));
        }
        section()
            .child(v.folders[self.vault.folder].name.clone())
            .child(self.caption("Group name"))
            .child(Input::new(&self.vault.fields[0]))
            .child(actions)
    }
    fn targets(&self, v: &OpenVault, item: Item, cx: &mut Context<Self>) -> Div {
        let mut list = section();
        for (i, g) in v.folders.iter().enumerate() {
            let id = g.id;
            if v.cloud().is_some_and(|c| c.group == id) {
                continue;
            }
            if let Item::Folder(source) = item
                && v.file
                    .database
                    .root()
                    .group_by_uuid(source)
                    .is_some_and(|g| g.group_by_uuid(id).is_some())
            {
                continue;
            }
            list = list.child(row().pl(px(16. * g.depth as f32)).child(
                Button::new(("target", i)).label(g.name.clone()).on_click(
                    cx.listener(move |s, _, w, cx| s.apply_change(Change::Move(item, id), w, cx)),
                ),
            ));
        }
        list
    }
    fn confirm(&self, v: &OpenVault, item: Item, cx: &mut Context<Self>) -> Div {
        let db = &v.file.database;
        let forever = db.in_recycle_bin(item.id()) || !db.meta().recycle_bin_enabled();
        let title = match item {
            Item::Folder(id) => db
                .root()
                .group_by_uuid(id)
                .map(|g| format!("{} and all contents", g.name())),
            Item::Login(id) => entry(v, id).map(|e| e.title().to_string()),
        };
        section()
            .child(title.unwrap_or_default())
            .child(self.caption(if forever {
                "This permanently deletes the item from the vault."
            } else {
                "You can restore this item from the recycle bin."
            }))
            .child(
                row().child(
                    button(
                        "confirm-delete",
                        if forever {
                            "Delete permanently"
                        } else {
                            "Move to recycle bin"
                        },
                    )
                    .on_click(cx.listener(move |s, _, w, cx| {
                        s.apply_change(
                            if forever {
                                Change::Purge(item)
                            } else {
                                Change::Trash(item)
                            },
                            w,
                            cx,
                        )
                    })),
                ),
            )
    }
    fn bin_tools(&self, v: &OpenVault, cx: &mut Context<Self>) -> Div {
        let db = &v.file.database;
        let mut list = section();
        let Some(bin) = db
            .meta()
            .recycle_bin()
            .and_then(|id| db.root().group_by_uuid(id))
        else {
            return list.child(self.caption(if db.meta().recycle_bin_enabled() {
                "Recycle bin is empty."
            } else {
                "Recycle bin is disabled for this database."
            }));
        };
        let groups = bin
            .groups()
            .iter()
            .map(|g| (Item::Folder(g.uuid()), format!("Group · {}", g.name())));
        let entries = bin
            .entries()
            .iter()
            .map(|e| (Item::Login(e.uuid()), e.title().to_owned()));
        if bin.groups().is_empty() && bin.entries().is_empty() {
            return list.child(self.caption("Recycle bin is empty."));
        }
        for (i, (item, name)) in groups.chain(entries).enumerate() {
            list = list.child(
                row()
                    .child(div().flex_1().truncate().child(name))
                    .child(Button::new(("restore", i)).label("Restore").on_click(
                        cx.listener(move |s, _, w, cx| {
                            s.apply_change(Change::Restore(item), w, cx)
                        }),
                    ))
                    .child(
                        Button::new(("purge", i))
                            .label("Delete permanently…")
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.set_panel(Some(Panel::Confirm(item)), w, cx)
                            })),
                    ),
            );
        }
        list
    }
    pub(super) fn history_tools(&self, e: &Entry, cx: &mut Context<Self>) -> Div {
        let id = e.uuid();
        let mut body = section();
        if e.history().is_empty() {
            body = body.child(self.caption("No previous versions."))
        }
        for (i, h) in e.history().iter().enumerate().rev() {
            body = body.child(
                row()
                    .child(self.caption(h.times().last_modification.to_iso()))
                    .child(h.title().to_owned())
                    .child(
                        Button::new(("history", i))
                            .label("Review")
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.set_panel(Some(Panel::Version(id, i)), w, cx)
                            })),
                    ),
            );
        }
        body
    }
    fn version(&self, v: &OpenVault, id: Uuid, i: usize, cx: &mut Context<Self>) -> Div {
        let Some(h) = entry(v, id).and_then(|e| e.history().get(i)) else {
            return section();
        };
        section()
            .child(h.times().last_modification.to_iso())
            .child(h.title().to_owned())
            .child(h.username().to_owned())
            .child(h.url().to_owned())
            .child(self.caption(format!(
                "{} attachments · {} custom fields",
                h.attachments().len(),
                h.custom_fields().len()
            )))
            .child(
                row().child(button("restore-version", "Restore this version").on_click(
                    cx.listener(move |s, _, w, cx| s.apply_change(Change::Version(id, i), w, cx)),
                )),
            )
    }
    pub(super) fn fields_tools(&self, e: &Entry, cx: &mut Context<Self>) -> Div {
        let id = e.uuid();
        let mut list =
            section().child(self.caption("Attributes").font_weight(FontWeight::SEMIBOLD));
        for (i, k) in e.custom_fields().keys().enumerate() {
            let name = k.clone();
            let key = k.clone();
            list = list.child(
                row()
                    .child(k.clone())
                    .child(
                        Button::new(("replace", i))
                            .label("Replace")
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.vault.fields[10]
                                    .update(cx, |f, cx| f.set_value(name.clone(), w, cx));
                                s.vault.fields[11].update(cx, |f, cx| f.focus(w, cx));
                            })),
                    )
                    .child(
                        Button::new(("remove", i))
                            .label("Remove")
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.apply_change(Change::Field(id, key.clone(), None), w, cx)
                            })),
                    ),
            );
        }
        list.child(Input::new(&self.vault.fields[10]))
            .child(Input::new(&self.vault.fields[11]).mask_toggle())
            .child(
                row().child(
                    button(
                        "field",
                        if self.vault.editing {
                            "Set protected field"
                        } else {
                            "Save protected field"
                        },
                    )
                    .on_click(cx.listener(move |s, _, w, cx| {
                        let value = |i: usize| s.vault.fields[i].read(cx).value().to_string();
                        s.apply_change(Change::Field(id, value(10), Some(value(11))), w, cx);
                    })),
                ),
            )
    }
    fn database_tools(&self, v: &OpenVault, cx: &mut Context<Self>) -> Div {
        let mut body = section().child(self.caption(format!(
                "{:?} · {} entries",
                v.file.version,
                v.rows
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| v.visible(*i, false))
                    .count()
            )));
        body = body.child(self.icon_setting(v, cx));
        let Source::Local { local, .. } = &v.source else {
            return body.child(self.caption(
                "Papamo · 32 MiB per encrypted vault, including attachments and history.",
            ));
        };
        body = body
            .child(filename(local.path()))
            .child(self.caption(
                "The previous encrypted version is saved alongside the vault as .pvault.bak.",
            ))
            .child(
                row()
                    .child(self.panel_button(
                        "change",
                        "Change master password…",
                        Panel::Password,
                        cx,
                    ))
                    .child(
                        button("open-next", "Open another vault…")
                            .on_click(cx.listener(|s, _, w, cx| s.choose_vault(w, cx))),
                    ),
            );
        for (i, other) in self.vault.parked.iter().enumerate() {
            if let Source::Local { local, .. } = &other.source {
                body =
                    body.child(
                        row()
                            .child(filename(local.path()))
                            .child(Button::new(("switch", i)).label("Switch").on_click(
                                cx.listener(move |s, _, w, cx| {
                                    let next = s.vault.parked.remove(i);
                                    s.switch_vault(next, w, cx);
                                }),
                            ))
                            .child(
                                Button::new(("merge", i))
                                    .label("Merge into current…")
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        s.set_panel(Some(Panel::Merge(i)), w, cx)
                                    })),
                            )
                            .child(
                                Button::new(("close", i))
                                    .label("Close")
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        s.vault.parked.remove(i);
                                        cx.notify();
                                    })),
                            ),
                    );
            }
        }
        body
    }
    fn merge_tools(&self, v: &OpenVault, i: usize, cx: &mut Context<Self>) -> Div {
        let Some(other) = self.vault.parked.get(i) else {
            return section();
        };
        let (Source::Local { local: from, .. }, Source::Local { local: to, .. }) =
            (&other.source, &v.source)
        else {
            return section();
        };
        section().child(format!("{} → {}",filename(from.path()),filename(to.path())))
            .child(self.caption("Keep the newer entry and retain older versions within the destination’s history limits. Skip the source recycle bin and linked Messages key."))
            .child(row().child(button("confirm-merge","Merge into current vault").primary().on_click(cx.listener(move|s,_,w,cx|s.merge_local(i,w,cx)))))
    }
    fn merge_local(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(target), Some(other)) = (&self.vault.opened, self.vault.parked.get(i)) else {
            return;
        };
        if target.cloud().is_some() || other.cloud().is_some() {
            return;
        }
        let mut file = target.file.clone();
        match pvault_store::manage::merge_logins(&mut file.database, &other.file.database) {
            Ok(()) => self.save_local(file, w, cx),
            Err(message) => {
                self.notice = message.into();
                cx.notify();
            }
        }
    }
    fn password_tools(&self, cx: &mut Context<Self>) -> Div {
        let mut body = section();
        for (i, label) in [
            (9, "Current password"),
            (2, "New password"),
            (3, "Confirm new password"),
        ] {
            body = body.child(self.caption(label)).child(if i == 2 {
                self.password_input(cx)
            } else {
                Input::new(&self.vault.fields[i]).mask_toggle()
            });
        }
        body.child(
            self.caption(
                "This also replaces the rolling backup with a copy under the new password.",
            ),
        )
        .child(
            row().child(
                button("rotate", "Change password")
                    .primary()
                    .on_click(cx.listener(|s, _, w, cx| s.rotate(w, cx))),
            ),
        )
    }
    fn rotate(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Source::Local { local, credentials }) =
            self.vault.opened.as_ref().map(|v| &v.source)
        else {
            return;
        };
        let local = local.clone();
        let value = |i: usize| Zeroizing::new(self.vault.fields[i].read(cx).value().to_string());
        let new = value(2);
        if new.is_empty() || new != value(3) || new == value(9) {
            self.notice = "Enter a different password and confirm it.".into();
            cx.notify();
            return;
        }
        let old = local_credentials(&value(9), credentials.key_file.clone());
        let credentials = local_credentials(&new, credentials.key_file.clone());
        self.run_vault(w, cx, move || {
            let (local, file) = local.change_password(&old, &credentials)?;
            OpenVault::from_file(file, Source::Local { local, credentials })
        });
    }
    pub(super) fn switch_vault(&mut self, next: OpenVault, w: &mut Window, cx: &mut Context<Self>) {
        let mut parked = std::mem::take(&mut self.vault.parked);
        if let Some(active) = self.vault.opened.take() {
            parked.push(active)
        }
        self.lock_app(w, cx);
        self.enter_vault(next, w, cx);
        self.vault.parked = parked;
    }
}
