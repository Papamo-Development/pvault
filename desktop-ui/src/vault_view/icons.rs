use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    collections::{BTreeSet, HashMap},
    io::Cursor,
};
use tokio::sync::oneshot;
mod cache;
mod fetch;
type Picture = Arc<gpui_kit::Image>;
const MAX_BYTES: usize = 256 * 1024;
const MAX_ICONS: usize = 256;

#[derive(Default)]
pub(super) struct Icons {
    saved: HashMap<Uuid, Picture>,
    hosts: HashMap<Uuid, String>,
    loaded: HashMap<String, Picture>,
    cache: Option<cache::Cache>,
    cancel: Option<oneshot::Sender<()>>,
    generation: Arc<()>,
    done: bool,
    choice: Option<bool>,
    checked: bool,
}
fn picture(data: &[u8]) -> Option<Picture> {
    if data.len() > MAX_BYTES {
        return None;
    }
    let format = image::guess_format(data).ok()?;
    if !matches!(format, image::ImageFormat::Png | image::ImageFormat::Ico) {
        return None;
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(512);
    limits.max_image_height = Some(512);
    limits.max_alloc = Some(8 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    if decoded.width().max(decoded.height()) > 512 {
        return None;
    }
    let mut png = Cursor::new(Vec::new());
    decoded
        .thumbnail(64, 64)
        .write_to(&mut png, image::ImageFormat::Png)
        .ok()?;
    Some(Arc::new(gpui_kit::Image::from_bytes(
        gpui_kit::ImageFormat::Png,
        png.into_inner(),
    )))
}

fn embedded_icon(xml: &str) -> Option<(String, Picture)> {
    if xml.len() > MAX_BYTES * 2 {
        return None;
    }
    let doc = roxmltree::Document::parse(xml).ok()?;
    let text = |name: &str| {
        doc.root_element()
            .children()
            .find(|n| n.has_tag_name(name))?
            .text()
    };
    let id = text("UUID")?.trim().to_owned();
    let bytes = STANDARD.decode(text("Data")?.trim()).ok()?;
    Some((id, picture(&bytes)?))
}

impl Icons {
    pub fn embedded(v: &OpenVault) -> Self {
        let mut state = Self::default();
        let db = &v.file.database;
        let images: HashMap<_, _> = db
            .meta()
            .custom_icons()
            .iter()
            .take(MAX_ICONS)
            .filter_map(|e| embedded_icon(e.xml()))
            .collect();
        for row in &v.rows {
            if let Some(image) = images.get(&row.icon) {
                state.saved.insert(row.id, image.clone());
            } else if let Some(host) = fetch::domain(&row.url) {
                state.hosts.insert(row.id, host);
            }
        }
        if !state.hosts.is_empty() {
            state.cache = cache::Cache::new(v);
        }
        state
    }
    pub(super) fn carry_forward(&self, db: &Connection, next: &Self) {
        let (Some(old), Some(new)) = (&self.cache, &next.cache) else {
            return;
        };
        let Ok(tx) = db.unchecked_transaction() else {
            return;
        };
        for host in next.hosts.values().collect::<BTreeSet<_>>() {
            old.transfer(&tx, host, new);
        }
        let _ = tx.commit();
    }
    fn lookup(&self, id: Uuid) -> Option<Picture> {
        self.saved
            .get(&id)
            .or_else(|| self.loaded.get(self.hosts.get(&id)?))
            .cloned()
    }
    fn finish(
        &mut self,
        db: &Connection,
        generation: &Arc<()>,
        result: HashMap<String, Option<Picture>>,
    ) {
        if !Arc::ptr_eq(generation, &self.generation) {
            return;
        }
        self.cancel = None;
        self.done = true;
        let Ok(tx) = db.unchecked_transaction() else {
            return;
        };
        for (host, image) in result {
            if let Some(cache) = &self.cache {
                cache.write(&tx, &host, image.as_ref());
            }
            if let Some(image) = image {
                self.loaded.insert(host, image);
            }
        }
        let _ = tx.commit();
    }
    fn pending(&mut self, db: &Connection) -> BTreeSet<String> {
        let mut pending = BTreeSet::new();
        let _ = cache::Cache::setup(db);
        for host in self.hosts.values().collect::<BTreeSet<_>>() {
            match self.cache.as_ref().and_then(|c| c.lookup(db, host)) {
                Some(Some(image)) => {
                    self.loaded.insert(host.clone(), image);
                }
                Some(None) => {}
                None => {
                    pending.insert(host.clone());
                }
            }
        }
        pending
    }
}

pub(super) fn icon_id(entry: &Entry) -> String {
    entry
        .extra()
        .iter()
        .find(|e| e.name() == "CustomIconUUID" && e.xml().len() < 256)
        .and_then(|e| {
            let doc = roxmltree::Document::parse(e.xml()).ok()?;
            Some(doc.root_element().text()?.trim().to_owned())
        })
        .unwrap_or_default()
}

impl OpenVault {
    fn icon_scope(&self) -> Vec<u8> {
        use sha2::{Digest, Sha256};
        let id = self
            .cloud()
            .map_or_else(|| self.file.database.root().uuid(), |c| c.session.subject);
        Sha256::digest(id.as_bytes()).to_vec()
    }
    fn icon_choice(&self, db: &Connection) -> Option<bool> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS desktop_icon_choice(scope BLOB PRIMARY KEY,enabled INTEGER NOT NULL)").ok()?;
        db.query_row(
            "SELECT enabled FROM desktop_icon_choice WHERE scope=?1",
            [self.icon_scope()],
            |r| r.get(0),
        )
        .ok()
    }
    fn remember_icons(&mut self, db: &Connection, allow: bool) {
        let _ = db.execute(
            "INSERT OR REPLACE INTO desktop_icon_choice(scope,enabled) VALUES(?1,?2)",
            rusqlite::params![self.icon_scope(), allow],
        );
        self.icons.choice = Some(allow);
    }
}
impl Dashboard {
    pub(super) fn site_icon(&self, row: &Row, size: f32) -> Div {
        let tile = div()
            .size(px(size))
            .flex_shrink_0()
            .rounded_md()
            .flex()
            .items_center()
            .justify_center();
        if let Some(icon) = self
            .vault
            .opened
            .as_ref()
            .and_then(|v| v.icons.lookup(row.id))
        {
            return tile
                .bg(rgb(0xffffff))
                .child(img(icon).size(px(size - 6.)).rounded_sm());
        }
        tile.bg(self.color(0xe8f0ff))
            .font_weight(FontWeight::SEMIBOLD)
            .child(
                row.title
                    .chars()
                    .next()
                    .unwrap_or('?')
                    .to_uppercase()
                    .to_string(),
            )
    }
    pub(super) fn icon_permission(&self, v: &OpenVault, cx: &mut Context<Self>) -> Div {
        let mut bar = div();
        if v.icons.checked && v.icons.choice.is_none() {
            bar=bar.h_flex().flex_wrap().items_center().gap_2().px_4().py_2().bg(self.color(0xf9fafb))
                .child(self.caption("Automatically load icons from saved websites? Sites will see your IP address.").flex_1().min_w(px(210.)));
            for (id, label, allow) in [
                ("no-icons", "Use initials", false),
                ("yes-icons", "Allow", true),
            ] {
                bar = bar.child(button(id, label).small().on_click(cx.listener(
                    move |s, _, _, cx| {
                        if let Some(v) = s.vault.opened.as_mut() {
                            v.remember_icons(&s.db, allow);
                        }
                        s.touch_vault();
                        cx.notify();
                    },
                )));
            }
        }
        bar
    }
    pub(super) fn poll_icons(&mut self, cx: &mut Context<Self>) {
        let Some(v) = self.vault.opened.as_mut() else {
            return;
        };
        if v.icons.hosts.is_empty() {
            return;
        }
        if !v.icons.checked {
            v.icons.checked = true;
            v.icons.choice = v.icon_choice(&self.db);
            cx.notify();
        }
        let icons = &mut v.icons;
        if icons.choice != Some(true) || icons.done || icons.cancel.is_some() {
            return;
        }
        let hosts = icons.pending(&self.db);
        if hosts.is_empty() {
            icons.done = true;
            cx.notify();
            return;
        }
        let generation = icons.generation.clone();
        let (tx, rx) = oneshot::channel();
        icons.cancel = Some(tx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { download(hosts, rx) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if let Some(v) = s.vault.opened.as_mut() {
                    v.icons.finish(&s.db, &generation, result);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
fn download(
    hosts: BTreeSet<String>,
    mut cancel: oneshot::Receiver<()>,
) -> HashMap<String, Option<Picture>> {
    let mut icons = HashMap::new();
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return icons;
    };
    rt.block_on(async {
        let mut tasks = tokio::task::JoinSet::new();
        let mut pending = hosts.into_iter().take(MAX_ICONS);
        loop {
            while tasks.len() < 6 {
                let Some(host) = pending.next() else {
                    break;
                };
                tasks.spawn(async move {
                    let picture = tokio::time::timeout(Duration::from_secs(5), fetch::get(&host))
                        .await
                        .ok()
                        .flatten();
                    (host, picture)
                });
            }
            tokio::select! {
                biased;
                _=&mut cancel=>break,
                next=tasks.join_next()=>match next {
                    None=>break,
                    Some(Ok((host,image)))=>{icons.insert(host,image);},
                    _=>{}
                }
            }
        }
    });
    icons
}

#[cfg(test)]
mod tests {
    use super::{Icons, MAX_BYTES, STANDARD, download, embedded_icon, icon_id, picture};
    use base64::Engine;
    use keepassxcr::{Entry, model::RawElement};
    use std::{io::Cursor, sync::Arc};
    #[test]
    fn embedded_png_and_ico_are_bounded_and_linked() {
        let mut e = Entry::new(String::new());
        e.extra_mut().push(RawElement::new(
            "CustomIconUUID".into(),
            "<CustomIconUUID>abc</CustomIconUUID>".into(),
        ));
        for format in [image::ImageFormat::Png, image::ImageFormat::Ico] {
            let mut buf = Cursor::new(vec![]);
            image::DynamicImage::new_rgba8(32, 32)
                .write_to(&mut buf, format)
                .unwrap();
            let xml = format!(
                "<Icon><UUID>abc</UUID><Data>{}</Data></Icon>",
                STANDARD.encode(buf.get_ref())
            );
            let (id, _) = embedded_icon(&xml).unwrap();
            assert!(icon_id(&e) == id);
        }
        assert!(picture(&vec![0; MAX_BYTES + 1]).is_none());
        assert!(picture(b"<svg/>").is_none());
        assert!(embedded_icon("<Icon/>").is_none());
    }
    #[test]
    fn stale_results_are_ignored() {
        let mut state = Icons::default();
        state.finish(
            &rusqlite::Connection::open_in_memory().unwrap(),
            &Arc::new(()),
            Default::default(),
        );
        assert!(!state.done);
    }
    #[test]
    #[ignore = "explicit live check using a public test domain"]
    fn public_icon() {
        let (_tx, rx) = tokio::sync::oneshot::channel();
        let images = download(["github.com".to_owned()].into(), rx);
        assert!(matches!(images.get("github.com"), Some(Some(_))));
    }
}
