use super::*;
use gpui_kit::assets::IconName;
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Preview {
    #[default]
    General,
    Advanced,
    History,
}
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sort {
    #[default]
    Title,
    Username,
    Url,
    Notes,
    Modified,
}
pub(super) fn catalog(icon: IconName) -> Icon {
    match gpui_kit::assets::AllAssets.load(&icon.path()) {
        Ok(Some(bytes)) => Icon::default().data(bytes.as_ref()),
        _ => Icon::new(icon),
    }
}
fn tool(id: &'static str, name: &'static str, icon: IconName) -> Button {
    Button::new(id).ghost().icon(catalog(icon)).tooltip(name)
}
fn rule(s: &Dashboard) -> Div {
    div().w(px(1.)).h(px(23.)).bg(s.color(0xd3d8df))
}
impl Dashboard {
    pub(super) fn order(&self, v: &OpenVault, indices: &mut [usize]) {
        indices.sort_by_cached_key(|&i| {
            let r = &v.rows[i];
            match self.vault.order {
                Sort::Title => &r.title,
                Sort::Username => &r.user,
                Sort::Url => &r.url,
                Sort::Notes => &r.notes,
                Sort::Modified => &r.modified,
            }
            .to_lowercase()
        });
        if self.vault.descending {
            indices.reverse();
        }
    }
    pub(super) fn sort_column(
        &self,
        title: &'static str,
        key: Sort,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(title)
            .h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_1()
            .cursor_pointer()
            .child(title)
            .when(self.vault.order == key, |d| {
                d.child(
                    catalog(if self.vault.descending {
                        IconName::ArrowDown
                    } else {
                        IconName::ArrowUp
                    })
                    .small(),
                )
            })
            .on_click(cx.listener(move |s, _, _, cx| {
                s.vault.descending = s.vault.order == key && !s.vault.descending;
                s.vault.order = key;
                s.touch_vault();
                cx.notify();
            }))
    }
    pub(super) fn toolbar(
        &self,
        v: &OpenVault,
        current: Option<usize>,
        auth: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut bar = div()
            .h_flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(self.color(0xd3d8df))
            .bg(self.color(0xf9fafb));
        if !auth {
            bar = bar
                .when(v.cloud().is_none(), |d| {
                    d.child(
                        tool("files", "Open vault", IconName::FolderOpen)
                            .on_click(cx.listener(|s, _, w, cx| s.choose_vault(w, cx))),
                    )
                })
                .child(
                    tool("vault-options", "Database settings", IconName::Database).on_click(
                        cx.listener(|s, _, w, cx| s.set_panel(Some(Panel::Vault), w, cx)),
                    ),
                )
                .child(
                    tool("groups-tools", "Manage groups", IconName::FolderCog).on_click(
                        cx.listener(|s, _, w, cx| s.set_panel(Some(Panel::Group), w, cx)),
                    ),
                )
                .child(rule(self));
        }
        bar = bar.child(
            tool(
                "new-record",
                if auth {
                    "Add authenticator"
                } else {
                    "Add entry"
                },
                IconName::CirclePlus,
            )
            .when(auth, |b| b.label("Add authenticator"))
            .on_click(cx.listener(move |s, _, w, cx| {
                s.vault.panel = None;
                s.vault.edit_id = None;
                s.vault.editing = true;
                s.vault.adding_auth = auth;
                s.vault.page = Default::default();
                s.vault.draft = (!auth).then(|| Entry::new(String::new()));
                s.reset_fields(w, cx);
                s.touch_vault();
                cx.notify();
            })),
        );
        if !auth {
            bar = bar
                .child(self.entry_actions(v, current, cx))
                .child(rule(self))
                .child(self.health_button(cx).ghost().small());
        }
        bar.child(
            div()
                .flex_1()
                .min_w(px(150.))
                .child(Input::new(self.vault.search.as_ref().unwrap()).small()),
        )
    }
    fn entry_actions(&self, v: &OpenVault, current: Option<usize>, cx: &mut Context<Self>) -> Div {
        let id = current.map(|i| v.rows[i].id);
        let off = id.is_none();
        let mut actions = div()
            .h_flex()
            .items_center()
            .gap_1()
            .flex_wrap()
            .child(
                tool("edit-login", "Edit entry", IconName::Pencil)
                    .disabled(off)
                    .on_click(cx.listener(move |s, _, w, cx| {
                        if let Some(i) = current {
                            s.edit_login(i, w, cx)
                        }
                    })),
            )
            .child(
                tool("duplicate", "Duplicate entry", IconName::CopyPlus)
                    .disabled(off)
                    .on_click(cx.listener(move |s, _, w, cx| {
                        if let Some(id) = id {
                            s.apply_change(Change::Duplicate(id), w, cx)
                        }
                    })),
            )
            .child(
                tool("move", "Move entry", IconName::FolderInput)
                    .disabled(off)
                    .on_click(cx.listener(move |s, _, w, cx| {
                        if let Some(id) = id {
                            s.set_panel(Some(Panel::Move(Item::Login(id))), w, cx)
                        }
                    })),
            )
            .child(
                tool("trash", "Delete entry", IconName::Trash)
                    .disabled(off)
                    .on_click(cx.listener(move |s, _, w, cx| {
                        if let Some(id) = id {
                            s.set_panel(Some(Panel::Confirm(Item::Login(id))), w, cx)
                        }
                    })),
            )
            .child(rule(self));
        for (key, label, icon, field) in [
            (
                "copy-user",
                "Copy username",
                IconName::User,
                CopyField::Username,
            ),
            (
                "copy-pass",
                "Copy password",
                IconName::KeyRound,
                CopyField::Password,
            ),
        ] {
            let copied = current.is_some_and(|i| self.copied(i, field));
            actions = actions.child(
                tool(key, label, if copied { IconName::Check } else { icon })
                    .disabled(off)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(i) = current {
                            s.copy_vault(i, field, cx)
                        }
                    })),
            );
        }
        actions
    }
    pub(super) fn shortcuts(&self, cx: &mut Context<Self>) -> Div {
        let mut list = div()
            .v_flex()
            .gap_1()
            .px_2()
            .pb_2()
            .border_t_1()
            .border_color(self.color(0xd3d8df))
            .pt_2()
            .child(
                self.caption("Searches and Tags")
                    .font_weight(FontWeight::SEMIBOLD)
                    .px_2(),
            );
        for (key, label, query, icon) in [
            ("all", "All Entries", "", IconName::Search),
            ("expired", "Expired", "is:expired", IconName::CalendarClock),
            ("weak", "Weak Passwords", "is:weak", IconName::TriangleAlert),
            ("totp", "TOTP Entries", "attr:+otp", IconName::Clock),
            ("files-list", "Attachments", "attach:?", IconName::Paperclip),
        ] {
            list = list.child(
                div()
                    .id(key)
                    .h_flex()
                    .gap_2()
                    .items_center()
                    .px_2()
                    .py_1()
                    .cursor_pointer()
                    .hover(|d| d.bg(self.color(0xdce2ea)))
                    .child(catalog(icon).small())
                    .child(div().text_sm().child(label))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        s.vault.folder = 0;
                        s.vault.selected = None;
                        s.set_panel(None, w, cx);
                        if let Some(search) = &s.vault.search {
                            search.update(cx, |input, cx| input.set_value(query, w, cx));
                        }
                    })),
            );
        }
        list
    }
    pub(super) fn inspector(
        &self,
        v: &OpenVault,
        i: usize,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let r = &v.rows[i];
        let root = v.file.database.root();
        let e = root.entry_by_uuid(r.id).unwrap();
        let group = root.group_by_uuid(r.group).unwrap();
        let tab = if self.vault.panel == Some(Panel::Entry(r.id)) {
            self.vault.preview
        } else {
            Preview::General
        };
        let mut tabs = div().h_flex().gap_1().items_center().flex_wrap();
        let id = r.id;
        for (name, kind) in [
            ("General", Preview::General),
            ("Advanced", Preview::Advanced),
            ("History", Preview::History),
        ] {
            tabs = tabs.child(
                button(name, name)
                    .small()
                    .ghost()
                    .when(kind == tab, |b| b.bg(self.color(0xdce2ea)))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        s.vault.selected = Some(i);
                        s.vault.preview = kind;
                        s.set_panel(
                            (kind != Preview::General).then_some(Panel::Entry(id)),
                            w,
                            cx,
                        );
                    })),
            );
        }
        let body = match tab {
            Preview::General => self.general(e, i, cx),
            Preview::Advanced => self.advanced(e, cx),
            Preview::History => self.history_tools(e, cx),
        };
        let mut title = div()
            .h_flex()
            .items_center()
            .gap_2()
            .child(self.site_icon(r, 28.))
            .child(
                cell(&format!("{}  /  {}", group.name(), r.title))
                    .font_weight(FontWeight::SEMIBOLD),
            );
        if let Some(a) = &r.account {
            let t = now();
            title =
                title
                    .child(button("detail-code", "Copy code").small().on_click(
                        cx.listener(move |s, _, _, cx| s.copy_vault(i, CopyField::Code, cx)),
                    ))
                    .child(self.countdown(a, t));
        }
        div()
            .v_flex()
            .h(px(height))
            .flex_shrink_0()
            .px_3()
            .py_2()
            .gap_1()
            .bg(self.color(0xf9fafb))
            .border_t_1()
            .border_color(self.color(0xd3d8df))
            .child(title)
            .child(tabs)
            .child(
                div()
                    .id(("inspector", tab as usize))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .border_t_1()
                    .border_color(self.color(0xdce0e5))
                    .child(body),
            )
    }
    fn general(&self, e: &Entry, i: usize, cx: &mut Context<Self>) -> Div {
        let expiry = if e.times().expires {
            e.times().expiry.to_iso()
        } else {
            "Never".into()
        };
        let mut left = div().v_flex().gap_1().flex_1().min_w_0();
        for (key, name, value, field) in [
            (
                "inspect-user",
                "Username",
                e.username(),
                CopyField::Username,
            ),
            (
                "inspect-pass",
                "Password",
                if e.password().expose_secret().is_empty() {
                    ""
                } else {
                    "••••••••"
                },
                CopyField::Password,
            ),
        ] {
            left = left.child(
                property(name, value).child(
                    tool(
                        key,
                        if self.copied(i, field) {
                            "Copied"
                        } else {
                            "Copy"
                        },
                        if self.copied(i, field) {
                            IconName::Check
                        } else {
                            IconName::Copy
                        },
                    )
                    .small()
                    .disabled(value.is_empty())
                    .on_click(cx.listener(move |s, _, _, cx| s.copy_vault(i, field, cx))),
                ),
            );
        }
        let right = div()
            .v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(property("URL", e.url()))
            .child(
                property("Expiration", &expiry)
                    .when(search::expired(e), |d| d.child(self.caption("Expired"))),
            );
        div()
            .v_flex()
            .gap_1()
            .pt_2()
            .child(div().h_flex().gap_3().child(left).child(right))
            .child(property("Tags", &e.tags().join(", ")))
            .child(property("Notes", e.notes()))
    }
}
fn property(name: &'static str, value: &str) -> Div {
    div()
        .h_flex()
        .items_center()
        .min_h(px(24.))
        .gap_2()
        .text_sm()
        .child(
            div()
                .w(px(83.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(name),
        )
        .child(cell(value))
}
