use super::*;
use keepassxcr::crypto::KeyFile;
pub(super) fn local_credentials(password: &str, key: Option<KeyFile>) -> Credentials {
    let mut builder = Credentials::builder();
    if !password.is_empty() {
        builder = builder.password(password.to_owned());
    }
    if let Some(k) = key {
        builder = builder.key_file(k);
    }
    builder.build()
}
pub(super) fn pick_file(
    label: &'static str,
    cx: &mut Context<Dashboard>,
) -> impl Future<Output = Option<PathBuf>> + use<> {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(label.into()),
    });
    async move { picked.await.ok()?.ok()??.into_iter().next() }
}
impl Dashboard {
    pub(super) fn key_file_control(&self, cx: &mut Context<Self>) -> Div {
        let active = self.vault.key_file.is_some();
        div().h_flex().gap_2().flex_wrap().child(
            button(
                "key-file",
                if active {
                    "Remove selected key file"
                } else {
                    "Use a key file…"
                },
            )
            .ghost()
            .on_click(cx.listener(move |s, _, w, cx| {
                if active {
                    s.vault.key_file = None;
                    cx.notify();
                    return;
                }
                s.pick_key(w, cx);
            })),
        )
    }
    fn pick_key(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.read_selected("Select key file", read_key, w, cx, |s, result, _, cx| {
            if s.vault.editing || !s.vault.show_form() {
                return;
            }
            s.vault.key_file = result;
            s.notice = if s.vault.key_file.is_some() {
                String::new()
            } else {
                "Choose a readable key file up to 16 MiB.".into()
            };
            s.touch_vault();
            cx.notify();
        });
    }
    pub(super) fn read_selected<T: Send + 'static>(
        &mut self,
        label: &'static str,
        load: fn(&std::path::Path) -> T,
        w: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let epoch = self.vault.epoch;
        let picked = pick_file(label, cx);
        let panel = self.vault.panel;
        let form = self.vault.fields.first().cloned();
        cx.spawn_in(w, async move |this, cx| {
            let Some(path) = picked.await else { return };
            let result = cx
                .background_executor()
                .spawn(async move { load(&path) })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                if epoch == s.vault.epoch
                    && !s.vault.busy
                    && panel == s.vault.panel
                    && form.as_ref() == s.vault.fields.first()
                {
                    done(s, result, w, cx)
                }
            });
        })
        .detach();
    }
}
fn read_key(path: &std::path::Path) -> Option<KeyFile> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > 16 * 1024 * 1024 {
        return None;
    }
    KeyFile::load(path).ok()
}
