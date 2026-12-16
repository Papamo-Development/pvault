use super::*;
use keepassxcr::model::Attachment;
use std::{
    io::{Read, Write},
    path::Path,
};
const MAX: u64 = 10 * 1024 * 1024;
const FAILED: &str = "Could not read the attachment.";
fn load(path: &Path) -> Result<Attachment, &'static str> {
    let name = path.file_name().and_then(|n| n.to_str()).ok_or(FAILED)?;
    let file = std::fs::File::open(path).map_err(|_| FAILED)?;
    if !file.metadata().map_err(|_| FAILED)?.is_file() {
        return Err(FAILED);
    }
    let mut bytes = Zeroizing::new(Vec::new());
    file.take(MAX + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| FAILED)?;
    if bytes.len() as u64 > MAX {
        return Err("Choose a file up to 10 MiB.");
    }
    Ok(Attachment::new(name.into(), std::mem::take(&mut *bytes)))
}
fn export(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut opts = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut out = opts.write(true).create_new(true).open(path)?;
    out.write_all(data)?;
    out.sync_all()
}
impl Dashboard {
    pub(in crate::vault_view) fn files_tools(&self, e: &Entry, cx: &mut Context<Self>) -> Div {
        let id = e.uuid();
        let mut body = section()
            .child(
                self.caption("Attachments")
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(self.caption(if self.in_cloud() {
                "10 MiB per new file · 32 MiB total encrypted vault, including history"
            } else {
                "10 MiB per new file · stored inside this KDBX"
            }));
        for (i, a) in e.attachments().iter().enumerate() {
            body = body.child(
                row()
                    .child(format!("{} · {} bytes", a.name(), a.data().len()))
                    .child(
                        Button::new(("export", i))
                            .label("Save unencrypted…")
                            .on_click(
                                cx.listener(move |s, _, w, cx| s.save_attachment(id, i, w, cx)),
                            ),
                    )
                    .child(
                        Button::new(("detach", i))
                            .label("Remove")
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.apply_change(Change::Detach(id, i), w, cx)
                            })),
                    ),
            );
        }
        body.child(
            row().child(
                button("attach", "Attach file…")
                    .on_click(cx.listener(move |s, _, w, cx| s.attach(id, w, cx))),
            ),
        )
    }
    fn attach(&mut self, id: Uuid, w: &mut Window, cx: &mut Context<Self>) {
        self.read_selected(
            "Attach",
            load,
            w,
            cx,
            move |s, result, w, cx| match result {
                Ok(a) => s.apply_change(Change::Attach(id, a), w, cx),
                Err(msg) => {
                    s.notice = msg.into();
                    cx.notify()
                }
            },
        );
    }
    fn attachment_entry(&self, id: Uuid) -> Option<&Entry> {
        if let Some(d) = &self.vault.draft {
            return (d.uuid() == id).then_some(d);
        }
        if self.vault.panel != Some(Panel::Entry(id)) {
            return None;
        }
        entry(self.vault.opened.as_ref()?, id)
    }
    fn save_attachment(&mut self, id: Uuid, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let epoch = self.vault.epoch;
        // Always suggest a fixed basename. An attachment name is untrusted KDBX data.
        let picked = cx.prompt_for_new_path(&dirs_downloads(), Some("attachment.bin"));
        cx.spawn_in(w, async move |this, cx| {
            let Some(path) = picked.await.ok().and_then(Result::ok).flatten() else {
                return;
            };
            let _ = this.update_in(cx, |s, _, cx| {
                if epoch != s.vault.epoch || s.vault.busy {
                    return;
                }
                let Some(a) = s.attachment_entry(id).and_then(|e| e.attachments().get(i)) else {
                    return;
                };
                s.notice = if export(&path, a.data()).is_ok() {
                    "Attachment saved."
                } else {
                    "Could not save. Choose a new writable file."
                }
                .into();
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX, export, load};
    #[test]
    fn import_is_bounded_and_export_never_clobbers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file.bin");
        let f = std::fs::File::create(&path).unwrap();
        f.set_len(MAX).unwrap();
        assert!(load(&path).unwrap().data().len() as u64 == MAX);
        f.set_len(MAX + 1).unwrap();
        assert!(load(&path).is_err());
        let out = dir.path().join("saved.bin");
        export(&out, &[1, 2, 3]).unwrap();
        assert!(export(&out, &[4]).is_err() && std::fs::read(&out).unwrap() == [1, 2, 3]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(out).unwrap().permissions().mode() & 0o077,
                0
            );
        }
    }
}
