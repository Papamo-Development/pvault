use super::*;
use gpui_kit::assets::IconName;
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    Entry,
    Advanced,
    Properties,
    History,
}
impl Dashboard {
    pub(super) fn apply_draft(&self, e: &mut Entry, draft: &Entry) {
        let mut next = draft.clone();
        next.set_title(e.title().to_owned());
        next.set_username(e.username().to_owned());
        next.set_url(e.url().to_owned());
        next.set_password(e.password().clone());
        if let Some(link) = e
            .custom_fields()
            .get("otp")
            .filter(|_| self.vault.edit_id.is_none())
        {
            next.set_custom_field("otp".into(), link.to_string(), true);
        }
        *next.times_mut() = *e.times();
        *next.history_mut() = std::mem::take(e.history_mut());
        *e = next;
    }
    pub(super) fn form_actions(&self, label: &'static str, cx: &mut Context<Self>) -> Div {
        div()
            .h_flex()
            .justify_end()
            .gap_2()
            .flex_wrap()
            .child(
                button(
                    "cancel-vault",
                    if self.vault.path.is_some() && self.vault.opened.is_none() {
                        "Close"
                    } else {
                        "Cancel"
                    },
                )
                .on_click(cx.listener(|s, _, w, cx| {
                    s.vault.editing = false;
                    s.vault.edit_id = None;
                    s.vault.key_file = None;
                    s.vault.path = None;
                    s.vault.create = false;
                    s.vault.draft = None;
                    s.vault.adding_auth = false;
                    s.reset_fields(w, cx);
                    s.notice.clear();
                    cx.notify();
                })),
            )
            .child(
                button("save-vault", label)
                    .primary()
                    .on_click(cx.listener(|s, _, w, cx| s.submit_vault(w, cx))),
            )
    }
    pub(super) fn advanced(&self, e: &Entry, cx: &mut Context<Self>) -> Div {
        div()
            .h_flex()
            .flex_wrap()
            .gap_3()
            .child(self.fields_tools(e, cx).flex_1().min_w(px(225.)))
            .child(self.files_tools(e, cx).flex_1().min_w(px(225.)))
    }
    pub(super) fn login_editor(&self, cx: &mut Context<Self>) -> Div {
        let (title, label, _) = self.form_spec();
        let Some(e) = &self.vault.draft else {
            return div();
        };
        let group = self
            .vault
            .opened
            .as_ref()
            .and_then(|v| {
                v.file
                    .database
                    .root()
                    .parent_of_entry(e.uuid())
                    .and_then(|id| v.file.database.root().group_by_uuid(id))
                    .or_else(|| {
                        v.file
                            .database
                            .root()
                            .group_by_uuid(v.folders[self.vault.folder].id)
                    })
            })
            .map_or("", Group::name);
        let page = match self.vault.page {
            Page::Entry => self.login_fields(cx),
            Page::Advanced => self.advanced(e, cx),
            Page::Properties => self.properties(e),
            Page::History => self.editor_history(e),
        };
        div()
            .v_flex()
            .size_full()
            .child(
                div()
                    .px_4()
                    .py_3()
                    .font_weight(FontWeight::SEMIBOLD)
                    .border_b_1()
                    .border_color(self.color(0xd3d8df))
                    .child(format!("{group}   /   {title}")),
            )
            .child(
                div()
                    .h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.edit_sections(cx))
                    .child(
                        div()
                            .id(("edit-page", self.vault.page as usize))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .p_4()
                            .child(page),
                    ),
            )
            .child(
                self.form_actions(label, cx)
                    .border_t_1()
                    .border_color(self.color(0xd3d8df))
                    .px_4()
                    .py_2(),
            )
    }
    fn edit_sections(&self, cx: &mut Context<Self>) -> Div {
        let mut menu = div()
            .v_flex()
            .w(px(155.))
            .h_full()
            .p_2()
            .gap_1()
            .border_r_1()
            .border_color(self.color(0xd3d8df))
            .bg(self.color(0xf1f3f6));
        for (label, icon, page) in [
            ("Entry", IconName::Pencil, Page::Entry),
            ("Advanced", IconName::Paperclip, Page::Advanced),
            ("Properties", IconName::Settings2, Page::Properties),
            ("History", IconName::FileClock, Page::History),
        ] {
            if self.vault.edit_id.is_none() && page == Page::History {
                continue;
            }
            menu = menu.child(
                div()
                    .id(label)
                    .h_flex()
                    .gap_2()
                    .items_center()
                    .text_sm()
                    .p_2()
                    .rounded_md()
                    .cursor_pointer()
                    .when(page == self.vault.page, |d| d.bg(self.color(0xdce2ea)))
                    .hover(|d| d.bg(self.color(0xe9eaee)))
                    .child(workspace::catalog(icon).small())
                    .child(label)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.vault.page = page;
                        s.touch_vault();
                        cx.notify();
                    })),
            );
        }
        menu
    }
    fn login_fields(&self, cx: &mut Context<Self>) -> Div {
        let mut form = div().v_flex().gap_2();
        for (index, label) in [
            (0, "Title"),
            (1, "Username"),
            (2, "Password"),
            (4, "URL"),
            (5, "Notes"),
            (6, "Tags"),
            (7, "Expires"),
            (3, "TOTP"),
        ] {
            if index == 3 && self.vault.edit_id.is_some() {
                continue;
            }
            let control = if index == 5 {
                div().child(input::Textarea::new(self.vault.notes.as_ref().unwrap()).h(px(82.)))
            } else {
                div().child(if index == 2 {
                    self.password_input(cx)
                } else {
                    Input::new(&self.vault.fields[index])
                })
            };
            form = form.child(
                div()
                    .h_flex()
                    .items_center()
                    .gap_3()
                    .child(self.caption(label).w(px(88.)).text_right())
                    .child(control.flex_1().min_w_0()),
            );
        }
        form
    }
    fn properties(&self, e: &Entry) -> Div {
        div()
            .v_flex()
            .gap_3()
            .child(self.caption("Unique identifier"))
            .child(e.uuid().to_string())
            .child(self.caption("Created"))
            .child(e.times().creation.to_iso())
            .child(self.caption("Last modified"))
            .child(e.times().last_modification.to_iso())
    }
    fn editor_history(&self, e: &Entry) -> Div {
        let mut body = div().v_flex().gap_2().child(
            self.caption("Review and restore versions from the History tab below the entry list."),
        );
        for h in e.history().iter().rev() {
            body = body.child(
                div()
                    .h_flex()
                    .gap_3()
                    .child(h.times().last_modification.to_iso())
                    .child(h.title().to_owned()),
            );
        }
        body
    }
}
