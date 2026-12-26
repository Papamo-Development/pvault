//! What the window keeps checking while it is open: another launch asking it to come forward,
//! the iPhone's health, updates, and new messages wherever the shown inbox keeps them.
use super::*;

/// Every step returns `None` once the window is gone, which ends its loop.
type This = WeakEntity<Dashboard>;

pub fn start(show: PathBuf, window: &mut Window, cx: &mut Context<Dashboard>) {
    cx.spawn_in(window, async move |this, cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(700))
                .await;
            if come_forward(&this, &show, cx).is_none() {
                break;
            }
        }
    })
    .detach();
    // Whether the iPhone is still sending, every ten minutes.
    cx.spawn(async move |this, cx| {
        while phone_health(&this, cx).await.is_some() {
            cx.background_executor()
                .timer(Duration::from_secs(600))
                .await;
        }
    })
    .detach();
    cx.spawn(async move |this, cx| {
        while this.update(cx, |s, cx| s.check_updates(cx)).is_ok() {
            cx.background_executor()
                .timer(Duration::from_secs(3600))
                .await;
        }
    })
    .detach();
    cx.spawn(async move |this, cx| while messages(&this, cx).await.is_some() {})
        .detach();
}

/// Another launch asked this window to come forward.
fn come_forward(this: &This, show: &std::path::Path, cx: &mut AsyncWindowContext) -> Option<()> {
    // pAutofill asking to connect: ask the person here.
    this.update_in(cx, |s, window, cx| {
        s.vault_tick(window, cx);
        s.ask_autofill(window, cx)
    })
    .ok()?;
    let Ok(wanted) = std::fs::read_to_string(show) else {
        return Some(());
    };
    let _ = std::fs::remove_file(show);
    this.update_in(cx, |s, window, cx| {
        if wanted.trim() == "settings" {
            s.show(Screen::Settings, cx);
        }
        window.activate_window();
        cx.activate(true);
    })
    .ok()
}

async fn phone_health(this: &This, cx: &mut AsyncApp) -> Option<()> {
    let source = this
        .read_with(cx, |s, _| s.files_source().map(|(i, _)| i))
        .ok()?;
    let Some(inbox) = source else {
        return Some(());
    };
    let health = cx
        .background_executor()
        .spawn(async move { inbox.call(reqwest::Method::GET, "/health", None).ok() })
        .await;
    this.update(cx, |s, cx| {
        if health.is_some() {
            s.phone_health = health;
            cx.notify();
        }
    })
    .ok()
}

/// One round of looking for new messages, then delivering queued ones.
async fn messages(this: &This, cx: &mut AsyncApp) -> Option<()> {
    hosted_page(this, cx).await?;
    contacts(this, cx).await?;
    mac_history(this, cx).await?;
    external_page(this, cx).await?;
    cx.background_executor().timer(Duration::from_secs(4)).await;
    // Deliver texts other apps queued, while this Mac is open.
    if replies::SUPPORTED
        && let Ok(Some((api, key))) =
            this.update(cx, |s, _| s.api().map(|a| (a, s.session_key.clone())))
    {
        cx.background_executor()
            .spawn(async move { replies::deliver(&api, key.as_deref()) })
            .await;
    }
    this.update(cx, |s, cx| {
        if let Ok(v) =
            s.db.query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))
            && s.data_version != v
        {
            s.data_version = v;
            s.refresh();
            cx.notify();
        }
    })
    .ok()
}

/// A papamo.dev inbox: fetch only when something arrived or the view changed.
async fn hosted_page(this: &This, cx: &mut AsyncApp) -> Option<()> {
    let hosted = this
        .read_with(cx, |s, _| {
            s.session_key.as_ref()?;
            s.hosted
                .clone()
                .map(|h| (h, s.page, s.starred, s.hosted_seen, s.vault_epoch()))
        })
        .ok()?;
    let Some((h, page, starred, seen, epoch)) = hosted else {
        return Some(());
    };
    let newest = relay::NEWEST.load(std::sync::atomic::Ordering::Relaxed);
    if seen == Some((newest, page, starred)) {
        return Some(());
    }
    let fetch = h.clone();
    let result = cx
        .background_executor()
        .spawn(async move { fetch.page(page, archive::LIMIT as i64) })
        .await;
    this.update(cx, |s, cx| {
        s.accept_hosted_page(epoch, &h, (newest, page, starred), result, cx);
    })
    .ok()
}

fn open_settings(path: &std::path::Path) -> Result<Connection, String> {
    Connection::open(path).map_err(|_| "Could not open settings.".to_string())
}

/// Names and photos from this Mac's Contacts for new senders.
async fn contacts(this: &This, cx: &mut AsyncApp) -> Option<()> {
    let Ok(Some((senders, key, settings, hosted, api))) = this.update(cx, |s, _| s.contacts_job())
    else {
        return Some(());
    };
    let result = cx
        .background_executor()
        .spawn(async move {
            let db = open_settings(&settings)?;
            mac_contacts::sync(&db, &key, &senders, |id, envelope| match (&hosted, &api) {
                (Some(h), _) => h.save_device_card(id, envelope),
                (None, Some(a)) => a
                    .save_device_card(id, envelope)
                    .map_err(|_| "Could not save a contact card.".to_string()),
                (None, None) => Err("Start the archive service to save contacts.".to_string()),
            })
        })
        .await;
    this.update(cx, |s, cx| {
        // Shown in Settings → Contacts, not as a notice every few minutes.
        s.contacts_error = result.err();
        s.hosted_seen = None;
        s.refresh();
        cx.notify();
    })
    .ok()
}

/// Photos, group chats, reactions and your own sent texts from Messages.
async fn mac_history(this: &This, cx: &mut AsyncApp) -> Option<()> {
    let Ok(Some((key, settings, inbox))) = this.update(cx, |s, _| s.messages_job()) else {
        return Some(());
    };
    let result = cx
        .background_executor()
        .spawn(async move {
            let db = open_settings(&settings)?;
            let stored = mac_messages::sync(&db, &key, &inbox)?;
            warn_missed_capture(&db, &key, &inbox);
            Ok::<_, String>(stored)
        })
        .await;
    this.update(cx, |s, cx| {
        match result {
            Ok(0) => s.messages_error = None,
            Ok(_) => {
                s.messages_error = None;
                s.hosted_seen = None;
                s.refresh();
            }
            Err(e) => s.messages_error = Some(e),
        }
        cx.notify();
    })
    .ok()
}

fn warn_missed_capture(db: &Connection, key: &str, inbox: &mac_messages::Inbox) {
    // Texts that reached this Mac but not pSMS: the iPhone automation may be off.
    if mac_messages::check_capture(db, key, inbox).unwrap_or(0) > 0 {
        otp::alert(
            "capture-missed",
            "Your iPhone stopped sending texts to pVault",
            "A text reached this Mac but not pVault. On your iPhone, open Shortcuts → Automation and turn pSMS Capture back on, set to Run Immediately.",
            None,
        );
    }
}

async fn external_page(this: &This, cx: &mut AsyncApp) -> Option<()> {
    let params = this
        .read_with(cx, |s, _| {
            s.local_external()
                .then(|| (s.path.clone(), s.page, s.starred))
        })
        .ok()?;
    let Some((path, page, starred)) = params else {
        return Some(());
    };
    let result = cx
        .background_executor()
        .spawn(async move {
            let mut cmd = setup::cli(&path).ok()?;
            cmd.args(["storage", "desktop-page", &page.to_string()]);
            if starred {
                cmd.arg("--starred");
            }
            let out = cmd.output().ok()?;
            if !out.status.success() {
                return None;
            }
            serde_json::from_slice::<serde_json::Value>(&out.stdout).ok()
        })
        .await;
    this.update(cx, |s, cx| {
        if !s.accepts_external_page(page, starred) {
            return;
        }
        if let Some(v) = result.and_then(|v| external_records(&s.db, &v)) {
            s.external_page = Some((page, starred, v.0));
            s.external_newest = v.1;
        } else {
            s.external_page = None;
            s.notice = "Could not reach the selected database.".into();
        }
        s.refresh();
        cx.notify();
    })
    .ok()
}

/// The records on a page of an external archive, and its newest position.
fn external_records(db: &Connection, v: &serde_json::Value) -> Option<(Vec<archive::Record>, i64)> {
    let mut records = Vec::new();
    for r in v["messages"].as_array()? {
        let time = db
            .query_row(
                "SELECT strftime('%Y-%m-%d %H:%M',?1,'unixepoch','localtime')",
                [r["archived_at"].as_i64()?],
                |r| r.get::<_, String>(0),
            )
            .ok()?;
        records.push(archive::Record {
            id: r["id"].as_str()?.into(),
            provider: r["sender"].as_str()?.into(),
            body: r["body"].as_str()?.into(),
            time: time.clone(),
            starred: r["starred"].as_i64() == Some(1),
            read: true,
            when: time,
            at: r["archived_at"].as_i64().unwrap_or_default(),
            ..Default::default()
        });
    }
    Some((records, v["newest"].as_i64()?))
}
