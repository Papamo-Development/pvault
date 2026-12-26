#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod access;
mod api;
#[path = "../../src/app_tokens.rs"]
#[allow(dead_code)]
mod app_tokens;
mod archive;
mod authenticator;
mod cards;
mod connect;
#[path = "../../src/device_api.rs"]
mod device_api;
mod health;
#[path = "../../src/hook_store.rs"]
mod hook_store;
mod hosted_login;
#[path = "../../src/kit.rs"]
mod kit;
mod launch;
mod login;
mod mac_contacts;
mod mac_messages;
#[path = "../../src/onboard.rs"]
mod onboard;
mod otp;
#[path = "../../src/recovery.rs"]
mod recovery;
mod relay;
mod replies;
mod setup;
mod vault_view;
mod watch;
use archive::Thread;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    component::{
        button::{Button, ButtonVariants},
        input::{Input, InputState},
        *,
    },
    *,
};
use rusqlite::{Connection, OpenFlags};
use std::{path::PathBuf, sync::Arc, time::Duration};

const INK: u32 = 0x20232b;
const MUTED: u32 = 0x586373;
const BLUE: u32 = 0x2366c9;
/// What the interface calls the computer pSMS runs on.
pub(crate) const THIS_COMPUTER: &str = if cfg!(target_os = "macos") {
    "this Mac"
} else if cfg!(windows) {
    "this PC"
} else {
    "this computer"
};
pub(crate) const THIS_COMPUTER_CAP: &str = if cfg!(target_os = "macos") {
    "This Mac"
} else if cfg!(windows) {
    "This PC"
} else {
    "This computer"
};
/// Replies send through Messages, so only pSMS for Mac offers them.
pub(crate) const READ_OR_REPLY: &str = if replies::SUPPORTED {
    "read and reply"
} else {
    "read your texts"
};
/// Photos from Messages by (message, file index); `None` while loading.
type Photos = std::collections::HashMap<(String, usize), Option<Arc<gpui_kit::Image>>>;
const GUIDE: &str = "https://www.papamo.dev/docs/papamo-sms";
#[derive(Clone, Copy, PartialEq)]
enum Screen {
    Passwords,
    Authenticators,
    Inbox,
    Settings,
    Setup,
}
struct Dashboard {
    vault: vault_view::VaultView,
    update: Option<String>,
    updating: bool,
    checking: bool,
    /// Opened at login: install an update as soon as the first check finds one.
    auto_update: bool,
    update_status: String,
    checked_at: Option<String>,
    db: Connection,
    path: PathBuf,
    external: bool,
    storage_engine: Option<&'static str>,
    storage_file: Entity<InputState>,
    migrating: bool,
    external_page: Option<(i64, bool, Vec<archive::Record>)>,
    external_newest: i64,
    screen: Screen,
    dark: bool,
    starred: bool,
    page: i64,
    older: bool,
    threads: Vec<Thread>,
    selected: Option<String>,
    search: Entity<InputState>,
    key: Entity<InputState>,
    endpoint: Entity<InputState>,
    form: connect::Form,
    delivery_url: Entity<InputState>,
    /// Reply from anywhere: recovery words, a self-hosted URL and its token.
    relay_words: Entity<InputState>,
    relay_url: Entity<InputState>,
    relay_token: Entity<InputState>,
    relay_kit: Option<String>,
    relay_busy: bool,
    /// The newest message already checked for one-time codes.
    code_rowid: i64,
    /// A papamo.dev inbox shown instead of the local archive, through the relay's connection.
    hosted: Option<Arc<relay::Relay>>,
    hosted_cards: std::collections::HashMap<String, cards::Entry>,
    /// A papamo.dev inbox's conversations from Messages, opened.
    hosted_chats: std::collections::HashMap<String, serde_json::Value>,
    /// What the shown hosted page reflects: newest message time, page and star filter.
    hosted_seen: Option<(i64, i64, bool)>,
    /// A computer token from setup, waiting for the recovery words to open the hosted inbox.
    pending_hosted: Option<String>,
    /// The Plus banner: closed for this session, and the "Don't show again" box.
    upsell_closed: bool,
    upsell_never: bool,
    /// The conversation pane's scroll, kept at the newest message as messages arrive or are sent.
    reading_scroll: ScrollHandle,
    settings_search: Entity<InputState>,
    settings_path: PathBuf,
    /// Senders already matched to this Mac's Contacts this session, and when all were last.
    contacts_done: std::collections::HashSet<String>,
    /// Photos from Messages, opened once and kept for this session; `None` while loading
    /// or when one could not be opened.
    photos: std::cell::RefCell<Photos>,
    /// pAutofill requests already shown, so each asks once.
    autofill_asked: std::collections::HashSet<String>,
    /// The inbox's `/health`: whether the iPhone is still sending, and a warning closed for now.
    phone_health: Option<serde_json::Value>,
    health_closed: bool,
    /// Why matching Mac Contacts last failed, shown in Settings.
    contacts_error: Option<String>,
    /// Why copying from Messages last failed, shown in Settings.
    messages_error: Option<String>,
    /// Texts already seen, so each new one notifies once, and which inbox they came from.
    alert_seen: std::collections::HashSet<String>,
    alert_source: Option<(bool, bool)>,
    contacts_full_at: Option<std::time::Instant>,
    reading_shown: std::cell::RefCell<(Option<String>, usize)>,
    expiry: Option<u32>,
    hook_url: Entity<InputState>,
    hook_token: Entity<InputState>,
    session_key: Option<String>,
    unlock_box: bool,
    notice: String,
    step: u8,
    reached: u8,
    folder: Option<PathBuf>,
    baseline: i64,
    logo: Arc<Image>,
    data_version: i64,
    /// Decrypted contact cards for the unlocked archive, keyed by contact ID.
    cards: std::collections::HashMap<String, cards::Entry>,
    card_open: bool,
    card_editing: bool,
    /// Name, company, job title and notes in the contact editor.
    card_fields: [Entity<InputState>; 4],
    /// Label and value inputs for each phone number and email being edited.
    phone_rows: Vec<(Entity<InputState>, Entity<InputState>)>,
    email_rows: Vec<(Entity<InputState>, Entity<InputState>)>,
    /// The photo being edited: None keeps the card's photo, Some(None) removes it.
    card_photo: Option<Option<(String, String)>>,
    reply: Entity<InputState>,
    sending: bool,
    /// Writing a new conversation, and who it goes to.
    composing: bool,
    /// The send-later choices are showing.
    later_open: bool,
    new_to: Entity<InputState>,
}
fn button(id: &'static str, label: &'static str) -> Button {
    let b = Button::new(id).label(label);
    let icon = match id {
        "refresh" | "check-updates" => IconName::RefreshCw,
        "disconnect" => IconName::Ban,
        "config" => IconName::Settings,
        "prev" | "back" => IconName::ChevronLeft,
        "next" | "verify" => IconName::ChevronRight,
        "copy-secret" | "command" => IconName::Copy,
        "connect" | "start" | "setup" | "prepare" | "save-hook" => IconName::Network,
        "activate" | "done" | "token-done" => IconName::Check,
        "filter" => IconName::Star,
        "unlock-switch" | "unlock" => {
            if label == "Lock archive" {
                IconName::EyeOff
            } else {
                IconName::Eye
            }
        }
        "files" => IconName::FolderOpen,
        "help" | "api-docs" => IconName::BookOpen,
        "return" => IconName::Inbox,
        "add-destination" => IconName::Plus,
        "direct" | "cf-login" | "ngrok-account" => IconName::Globe,
        "appearance" => {
            if label == "Use light mode" {
                IconName::Sun
            } else {
                IconName::Moon
            }
        }
        _ => return b,
    };
    b.icon(icon)
}
impl Dashboard {
    /// Installs the downloaded update and restarts pSMS.
    fn apply_update(&mut self, cx: &mut Context<Self>) {
        let Some(selected) = self.update.clone() else {
            return;
        };
        self.updating = true;
        cx.notify();
        let path = self.path.clone();
        cx.spawn(async move |this, cx| {
            let ok = cx
                .background_executor()
                .spawn(async move {
                    setup::cli(&path)
                        .and_then(|mut cmd| cmd.args(["update", "--restart", &selected]).output())
                        .is_ok_and(|o| o.status.success())
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if ok {
                    cx.quit()
                } else {
                    s.updating = false;
                    s.notice = "Could not apply the update. Try again or run psms update.".into();
                    cx.notify()
                }
            });
        })
        .detach()
    }
    fn check_updates(&mut self, cx: &mut Context<Self>) {
        if self.checking || self.updating {
            return;
        }
        self.checking = true;
        self.update_status = "Checking for updates…".into();
        let path = self.path.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let out = setup::cli(&path)
                        .and_then(|mut cmd| cmd.args(["update", "--prepare"]).output())
                        .map_err(|e| e.to_string())?;
                    if !out.status.success() {
                        return Err(String::from_utf8_lossy(&out.stderr)
                            .trim()
                            .trim_start_matches("Error: ")
                            .to_string());
                    }
                    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.checking = false;
                s.checked_at =
                    s.db.query_row(
                        "SELECT strftime('%Y-%m-%d %H:%M','now','localtime')",
                        [],
                        |r| r.get(0),
                    )
                    .ok();
                match result {
                    Ok(v) if v.is_empty() => {
                        s.update = None;
                        s.update_status = "You’re up to date.".into();
                    }
                    Ok(v) => {
                        s.update_status = format!(
                            "Version {v} is ready. Restart now or reopen pVault to apply it."
                        );
                        s.update = Some(v);
                        if s.auto_update {
                            s.auto_update = false;
                            s.apply_update(cx);
                            return;
                        }
                    }
                    Err(e) => s.update_status = format!("Update check failed. {e}"),
                }
                s.auto_update = false;
                cx.notify();
            });
        })
        .detach();
    }
    fn color(&self, light: u32) -> Rgba {
        let dark = match light {
            INK => 0xf3f4f7,
            MUTED => 0xb5bdca,
            0xffffff => 0x191b20,
            0xf1f3f6 | 0xf0f3f8 => 0x25282f,
            0xf9fafb | 0xf3f4f6 => 0x22252b,
            0xdce0e5 | 0xd3d8df | 0xd9dfe7 => 0x41454e,
            0xd7dce3 | 0xdce2ea => 0x414854,
            0xe9eaee => 0x32363d,
            0xe8f0ff => 0x24334a,
            other => other,
        };
        rgb(if self.dark { dark } else { light })
    }
    fn heading(&self, text: impl Into<SharedString>) -> Div {
        div()
            .text_2xl()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(self.color(INK))
            .child(text.into())
    }
    fn caption(&self, text: impl Into<SharedString>) -> Div {
        div()
            .text_sm()
            .text_color(self.color(MUTED))
            .child(text.into())
    }

    /// The next batch of senders to match with this Mac's Contacts: everyone every 30 minutes,
    /// and anyone new in between.
    /// Shows a waiting pAutofill request: Allow hands that browser a token and the key.
    fn ask_autofill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.external || self.in_cloud() || !self.workspace_open() || self.session_key.is_none()
        {
            return;
        }
        let waiting: Option<(String, String)> = self
            .db
            .query_row(
                "SELECT id, origin FROM autofill_requests WHERE status='waiting' AND created >= unixepoch()-300 ORDER BY created LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .ok();
        let Some((id, origin)) = waiting else { return };
        if !self.autofill_asked.insert(id.clone()) {
            return;
        }
        let browser = if origin.starts_with("moz-extension://") {
            "Firefox"
        } else if origin.starts_with("safari-web-extension://") {
            "Safari"
        } else {
            "your browser"
        };
        let me = cx.entity();
        window.activate_window();
        cx.activate(true);
        let body = format!(
            "pAutofill in {browser} wants to read verification codes from your texts. Allow it only if you just clicked Connect in the extension."
        );
        window.open_dialog(cx, move |dialog, _, _| {
            let (allow, deny) = (me.clone(), me.clone());
            let (yes, no) = (id.clone(), id.clone());
            dialog
                .title("Connect pAutofill?")
                .w(px(500.))
                .child(div().v_flex().gap_3().child(body.clone()))
                .footer(
                    div()
                        .h_flex()
                        .gap_2()
                        .child(Button::new("autofill-deny").label("Don't allow").on_click(
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                deny.update(cx, |s, cx| {
                                    let _ = s.db.execute(
                                        "UPDATE autofill_requests SET status='denied' WHERE id=?1",
                                        [&no],
                                    );
                                    cx.notify()
                                });
                            },
                        ))
                        .child(
                            Button::new("autofill-allow")
                                .primary()
                                .label("Allow")
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    allow.update(cx, |s, cx| s.grant_autofill(yes.clone(), cx));
                                }),
                        ),
                )
        });
    }
    /// Issues a browser token for the open inbox and leaves it, with the key, for the extension.
    fn grant_autofill(&mut self, id: String, cx: &mut Context<Self>) {
        if self.in_cloud() || !self.workspace_open() || self.session_key.is_none() {
            return;
        }
        let grant = match (&self.hosted, &self.session_key, self.api()) {
            (Some(h), _, _) => h
                .call(reqwest::Method::POST, "/auth/browser", None)
                .and_then(|v| {
                    v["token"]
                        .as_str()
                        .map(|t| serde_json::json!({"token": t, "key": h.key(), "server": relay::HOSTED, "username": "papamo.dev"}))
                        .ok_or_else(|| "papamo.dev didn't issue a browser token.".to_string())
                }),
            (None, Some(key), Some(api)) => app_tokens::issue(&self.db, "browser", Some(7))
                .map(|t| serde_json::json!({"token": t, "key": key, "server": api.base(), "username": "pVault on this computer"}))
                .map_err(|_| "Could not create a browser token.".to_string()),
            (None, None, _) => Err("Unlock pVault first, then choose Connect in the extension again.".into()),
            (None, Some(_), None) => Err("Start the archive service, then choose Connect in the extension again.".into()),
        };
        match grant {
            Ok(grant) => {
                let _ = self.db.execute(
                    "UPDATE autofill_requests SET status='approved', grant=?1 WHERE id=?2",
                    rusqlite::params![grant.to_string(), id],
                );
                self.notice = "pAutofill is connected in your browser.".into();
            }
            Err(e) => {
                let _ = self.db.execute(
                    "UPDATE autofill_requests SET status='denied' WHERE id=?1",
                    [&id],
                );
                self.notice = e;
            }
        }
        cx.notify()
    }
    /// Where this inbox's files come from, and the key that opens them.
    fn files_source(&self) -> Option<(mac_messages::Inbox, String)> {
        match (&self.hosted, self.api(), &self.session_key) {
            (Some(h), _, Some(key)) => Some((mac_messages::Inbox::Hosted(h.clone()), key.clone())),
            (None, Some(a), Some(k)) => Some((mac_messages::Inbox::Local(a), k.clone())),
            _ => None,
        }
    }
    /// Starts opening a photo the reading pane wants; it appears when ready.
    fn want_photo(&self, id: &str, index: usize, mime: &str, cx: &mut Context<Self>) {
        let slot = (id.to_string(), index);
        if self.photos.borrow().contains_key(&slot) {
            return;
        }
        self.photos.borrow_mut().insert(slot.clone(), None);
        let Some((inbox, key)) = self.files_source() else {
            return;
        };
        let format = match mime {
            "image/png" => gpui_kit::ImageFormat::Png,
            "image/gif" => gpui_kit::ImageFormat::Gif,
            "image/webp" => gpui_kit::ImageFormat::Webp,
            _ => gpui_kit::ImageFormat::Jpeg,
        };
        let id = id.to_string();
        let epoch = self.vault_epoch();
        cx.spawn(async move |this, cx| {
            let bytes = cx
                .background_executor()
                .spawn(async move { inbox.attachment(&key, &id, index) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.vault_epoch() == epoch
                    && let Ok(bytes) = bytes
                {
                    s.photos.borrow_mut().insert(
                        slot,
                        Some(Arc::new(gpui_kit::Image::from_bytes(format, bytes))),
                    );
                }
                cx.notify()
            });
        })
        .detach();
    }
    /// Saves a file that came with a message to Downloads.
    fn save_file(&mut self, id: String, index: usize, name: String, cx: &mut Context<Self>) {
        let Some((inbox, key)) = self.files_source() else {
            self.notice = "Unlock the archive to save files.".into();
            return;
        };
        self.notice = format!("Saving {name}…");
        cx.spawn(async move |this, cx| {
            let saved = cx
                .background_executor()
                .spawn(async move {
                    let bytes = inbox.attachment(&key, &id, index)?;
                    let dir = std::env::var_os("HOME")
                        .map(|h| PathBuf::from(h).join("Downloads"))
                        .ok_or("Could not find Downloads.")?;
                    let safe: String = name
                        .chars()
                        .map(|c| {
                            if matches!(c, '/' | '\\' | ':') {
                                '_'
                            } else {
                                c
                            }
                        })
                        .collect();
                    let path = dir.join(if safe.is_empty() {
                        "pVault file".into()
                    } else {
                        safe
                    });
                    std::fs::write(&path, bytes)
                        .map_err(|_| "Could not save the file.".to_string())?;
                    Ok::<_, String>(path)
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.notice = match saved {
                    Ok(path) => format!("Saved to {}.", path.display()),
                    Err(e) => e,
                };
                cx.notify()
            });
        })
        .detach();
    }
    /// What copying from Messages needs: the key, settings and where records go.
    fn messages_job(&self) -> Option<(String, PathBuf, mac_messages::Inbox)> {
        if self.in_cloud()
            || !cfg!(target_os = "macos")
            || mac_messages::mode(&self.db) == mac_messages::Mode::Off
        {
            return None;
        }
        let inbox = match (&self.hosted, self.api()) {
            (Some(h), _) => mac_messages::Inbox::Hosted(h.clone()),
            (None, Some(a)) => mac_messages::Inbox::Local(a),
            (None, None) => return None,
        };
        let key = match &self.hosted {
            Some(h) => h.key().to_string(),
            None => self.session_key.clone()?,
        };
        Some((key, self.settings_path.clone(), inbox))
    }
    #[allow(clippy::type_complexity)]
    fn contacts_job(
        &mut self,
    ) -> Option<(
        Vec<String>,
        String,
        PathBuf,
        Option<Arc<relay::Relay>>,
        Option<api::Api>,
    )> {
        if self.in_cloud() || !mac_contacts::enabled(&self.db) {
            return None;
        }
        let key = self.session_key.clone()?;
        // Everyone who texts you, including each person in a group chat.
        let mut senders: Vec<String> = self
            .threads
            .iter()
            .flat_map(|t| {
                std::iter::once(t.title.clone())
                    .chain(t.items.iter().filter_map(|m| m.from.clone()))
            })
            .filter(|t| mac_contacts::number_key(t).is_some())
            .collect();
        senders.sort();
        senders.dedup();
        let due = self
            .contacts_full_at
            .is_none_or(|t| t.elapsed() > Duration::from_secs(1800));
        let batch: Vec<String> = if due {
            self.contacts_full_at = Some(std::time::Instant::now());
            senders
        } else {
            senders
                .into_iter()
                .filter(|s| !self.contacts_done.contains(s))
                .collect()
        };
        if batch.is_empty() {
            return None;
        }
        self.contacts_done.extend(batch.iter().cloned());
        Some((
            batch,
            key,
            self.settings_path.clone(),
            self.hosted.clone(),
            self.api(),
        ))
    }
    /// Announces one-time codes in texts that arrived since the last check.
    fn check_codes(&mut self) {
        if self.external || self.hosted.is_some() {
            return;
        }
        let Some(key) = self.session_key.clone() else {
            return;
        };
        let since = self.code_rowid;
        let rows: Vec<(i64, String, String)> = self
            .db
            .prepare("SELECT rowid,id,body FROM messages WHERE rowid>?1 AND sender='papamo:encrypted:v1' AND archived_at>unixepoch()-?2 ORDER BY rowid")
            .and_then(|mut stmt| {
                stmt.query_map(rusqlite::params![since, otp::RECENT_SECS], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                    .collect()
            })
            .unwrap_or_default();
        if let Ok(newest) =
            self.db
                .query_row("SELECT coalesce(max(rowid),0) FROM messages", [], |r| {
                    r.get(0)
                })
        {
            self.code_rowid = newest;
        }
        if !otp::enabled(&self.db) {
            return;
        }
        for (_, id, body) in rows {
            if let Some((sender, text, false)) = archive::open_message(&key, &body)
                && let Some(code) = otp::code(&text)
            {
                otp::announce(&id, &sender, &code);
            }
        }
    }
    fn accept_hosted_page(
        &mut self,
        epoch: u64,
        source: &Arc<relay::Relay>,
        stamp: (i64, i64, bool),
        result: Result<(serde_json::Value, serde_json::Value), String>,
        cx: &mut Context<Self>,
    ) {
        if self.vault_epoch() != epoch
            || self.session_key.is_none()
            || !self
                .hosted
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, source))
        {
            return;
        }
        let (_, page, starred) = stamp;
        match result {
            Ok((messages, cards)) => {
                let records = messages["messages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|r| !starred || r["starred"] == true)
                    .filter_map(|r| {
                        let (time, when) = archive::times(&self.db, r["received_at"].as_i64()?)?;
                        archive::Record::from_api(r, time, when)
                    })
                    .collect();
                self.external_page = Some((page, starred, records));
                self.hosted_cards = cards::from_hosted(&cards, source.key());
                self.hosted_chats = archive::chats_from_api(&messages, source.key());
            }
            Err(e) => self.notice = e,
        }
        self.hosted_seen = Some(stamp);
        self.refresh();
        cx.notify();
    }
    fn refresh(&mut self) {
        if !self.has_open_vault() {
            return;
        }
        self.restore_external_archive();
        self.check_codes();
        let page = if self.external || self.hosted.is_some() {
            let records = self
                .external_page
                .as_ref()
                .filter(|(page, star, _)| *page == self.page && *star == self.starred)
                .map(|(_, _, items)| items.clone())
                .unwrap_or_default();
            Ok(archive::group(
                records,
                self.session_key.as_deref(),
                &self.hosted_chats,
            ))
        } else {
            archive::read(
                &self.db,
                self.page,
                self.starred,
                self.session_key.as_deref(),
            )
        };
        match page {
            Ok((threads, older)) => {
                if !threads
                    .iter()
                    .any(|t| Some(&t.key) == self.selected.as_ref())
                {
                    self.selected = threads.first().map(|t| t.key.clone())
                }
                self.threads = threads;
                self.older = older;
                self.cards = match (&self.session_key, self.external) {
                    (Some(_), _) if self.hosted.is_some() => self.hosted_cards.clone(),
                    (Some(key), false) => cards::load(&self.db, key),
                    _ => Default::default(),
                };
                archive::settle_contacts(&mut self.threads, &self.cards);
                self.mark_selected_read();
                self.announce_new();
            }
            Err(_) => self.notice = "Could not read this archive. Refresh to try again.".into(),
        }
    }
    /// Notifies once for each text that arrives while pSMS is open. The first look at an
    /// inbox only records what is already there.
    fn announce_new(&mut self) {
        // Wait for a loaded inbox, so the first page isn't mistaken for new texts.
        if self.page != 0 || self.starred || self.threads.is_empty() {
            return;
        }
        let source = (self.hosted.is_some(), self.session_key.is_some());
        let primed = self.alert_source == Some(source);
        if !primed {
            self.alert_seen.clear();
            self.alert_source = Some(source);
        }
        let _ = self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS desktop_alerted(id TEXT PRIMARY KEY, at INTEGER NOT NULL DEFAULT (unixepoch()));
             DELETE FROM desktop_alerted WHERE at < unixepoch() - 86400;",
        );
        let fresh = self.fresh_texts(primed);
        let alerts = otp::alerts_enabled(&self.db);
        let codes = otp::enabled(&self.db);
        for text in fresh.into_iter().take(5) {
            announce(text, alerts, codes);
        }
    }
    /// The name and photo a new text is announced with.
    fn sender(&self, thread: &Thread) -> (String, Option<(String, String)>) {
        let entry = thread.contact.as_ref().and_then(|c| self.cards.get(c));
        let name = entry
            .map(|e| e.card.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| thread.title.clone());
        let photo = entry.and_then(|e| e.card.photo.clone());
        (name, photo)
    }
    /// Unannounced texts from the last few minutes, once each, even across restarts.
    fn fresh_texts(&mut self, primed: bool) -> Vec<FreshText> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or_default();
        let mut fresh = Vec::new();
        for thread in &self.threads {
            for mail in thread.items.iter().filter(|m| !m.outgoing) {
                // Only texts from the last few minutes, each once, even across restarts.
                if !self.alert_seen.insert(mail.id.clone()) || !primed || now - mail.at > 300 {
                    continue;
                }
                if !first_alert(&self.db, &mail.id) {
                    continue;
                }
                let (name, photo) = self.sender(thread);
                fresh.push((mail.id.clone(), name, mail.text.clone(), mail.locked, photo));
            }
        }
        fresh
    }
    /// The open conversation counts as read once its messages can be read.
    fn mark_selected_read(&mut self) {
        if (self.external && self.hosted.is_none())
            || self.session_key.is_none()
            || self.screen != Screen::Inbox
        {
            return;
        }
        let Some(thread) = self
            .threads
            .iter_mut()
            .find(|t| Some(&t.key) == self.selected.as_ref())
        else {
            return;
        };
        let unread: Vec<String> = thread
            .items
            .iter()
            .filter(|m| !m.read && !m.locked)
            .map(|m| m.id.clone())
            .collect();
        if unread.is_empty() {
            return;
        }
        let marked = match &self.hosted {
            Some(hosted) => hosted.mark_read(&unread).is_ok(),
            None => self.api().is_some_and(|api| api.mark_read(&unread).is_ok()),
        };
        if marked
            && let Some(thread) = self
                .threads
                .iter_mut()
                .find(|t| Some(&t.key) == self.selected.as_ref())
        {
            for mail in thread.items.iter_mut().filter(|m| unread.contains(&m.id)) {
                mail.read = true;
            }
        }
    }
    fn show(&mut self, screen: Screen, cx: &mut Context<Self>) {
        if self.in_cloud() && matches!(screen, Screen::Setup | Screen::Settings) {
            cx.open_url("https://www.papamo.dev/sms/inbox");
            return;
        }
        self.screen = screen;
        self.notice.clear();
        self.unlock_box = false;
        self.refresh();
        cx.notify();
    }
    fn toggle_filter(&mut self, cx: &mut Context<Self>) {
        let next = !self.starred;
        match self.db.execute("INSERT INTO desktop_preferences(id,starred_only) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET starred_only=excluded.starred_only",[next]){
            Ok(_)=>{self.starred=next;self.page=0;self.refresh()},Err(_)=>self.notice="Could not save inbox preference.".into(),
        }
        cx.notify();
    }
    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let mut list = div()
            .id("thread-list")
            .v_flex()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_2()
            .gap_1();
        let mut shown = 0;
        for (i, t) in self.threads.iter().enumerate() {
            if !query.is_empty()
                && !t.title.to_lowercase().contains(&query)
                && !t
                    .items
                    .iter()
                    .any(|m| !m.locked && m.text.to_lowercase().contains(&query))
            {
                continue;
            }
            shown += 1;
            let m = &t.items[0];
            let selected = self.selected.as_ref() == Some(&t.key);
            let initials = if m.locked {
                "•".into()
            } else {
                t.title
                    .split_whitespace()
                    .take(2)
                    .filter_map(|s| s.chars().next())
                    .collect::<String>()
            };
            let preview: String = if m.locked {
                "Unlock to read".into()
            } else {
                m.text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(120)
                    .collect()
            };
            let unread = t.items.iter().any(|m| !m.read && !m.locked);
            let when = m.when.clone();
            let key = t.key.clone();
            let entry = t.contact.as_ref().and_then(|c| self.cards.get(c));
            let name = entry
                .map(|e| e.card.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| t.title.clone());
            list = list.child(
                div()
                    .id(("conversation", i))
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .pl_1()
                    .pr_3()
                    .py_2()
                    .rounded_lg()
                    .cursor_pointer()
                    .bg(if selected {
                        rgb(0x0a7cff)
                    } else {
                        self.color(0xf1f3f6)
                    })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.selected = Some(key.clone());
                        s.composing = false;
                        s.show(Screen::Inbox, cx)
                    }))
                    .child(
                        // Unread conversations get a blue dot, as in Messages.
                        div()
                            .flex_shrink_0()
                            .size(px(8.))
                            .rounded_full()
                            .when(unread && !selected, |d| d.bg(rgb(0x0a7cff))),
                    )
                    .child(self.avatar(entry, initials, 40., selected))
                    .child(
                        div()
                            .v_flex()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .h_flex()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(self.color(if selected {
                                                0xfffffe
                                            } else {
                                                INK
                                            }))
                                            .child(name),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_xs()
                                            .text_color(self.color(if selected {
                                                0xe6efff
                                            } else {
                                                MUTED
                                            }))
                                            .child(when),
                                    ),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .line_clamp(2)
                                    .text_color(self.color(if selected { 0xe6efff } else { MUTED }))
                                    .child(preview),
                            ),
                    ),
            );
        }
        if shown == 0 {
            list = list.child(div().p_3().child(self.caption(if query.is_empty() {
                "Your conversations will appear here."
            } else {
                "No matches on this page."
            })))
        }
        div()
            .v_flex()
            .w(px(278.))
            .h_full()
            .flex_shrink_0()
            .bg(self.color(0xf1f3f6))
            .border_r_1()
            .border_color(self.color(0xd3d8df))
            .child(
                div()
                    .v_flex()
                    .p_4()
                    .gap_3()
                    .child(
                        div()
                            .h_flex()
                            .items_center()
                            .gap_2()
                            .child(img(self.logo.clone()).size(px(30.)))
                            .child(self.heading("Messages"))
                            .when(
                                replies::SUPPORTED && self.session_key.is_some() && !self.external,
                                |row| {
                                    row.child(div().flex_1()).child(
                                        Button::new("new-message")
                                            .icon(IconName::Plus)
                                            .ghost()
                                            .tooltip("New message")
                                            .on_click(cx.listener(|s, _, window, cx| {
                                                s.composing = true;
                                                s.card_open = false;
                                                s.new_to.update(cx, |i, cx| {
                                                    i.set_value("", window, cx);
                                                    i.focus(window, cx);
                                                });
                                                cx.notify()
                                            })),
                                    )
                                },
                            ),
                    )
                    .child(Input::new(&self.search))
                    .child(
                        div()
                            .h_flex()
                            .gap_2()
                            .child(
                                button(
                                    "filter",
                                    if self.starred {
                                        "Starred only"
                                    } else {
                                        "All messages"
                                    },
                                )
                                .on_click(cx.listener(|s, _, _, cx| s.toggle_filter(cx))),
                            )
                            .child(button("refresh", "Refresh").ghost().on_click(cx.listener(
                                |s, _, _, cx| {
                                    s.refresh();
                                    cx.notify()
                                },
                            ))),
                    ),
            )
            .child(list)
            .child(
                div()
                    .h_flex()
                    .gap_1()
                    .px_3()
                    .py_2()
                    .child(
                        button("prev", "Newer")
                            .ghost()
                            .disabled(self.page == 0)
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.page = (s.page - 1).max(0);
                                s.refresh();
                                cx.notify()
                            })),
                    )
                    .child(
                        button("next", "Older")
                            .ghost()
                            .disabled(!self.older)
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.page += 1;
                                s.refresh();
                                cx.notify()
                            })),
                    ),
            )
            .child(
                div()
                    .border_t_1()
                    .border_color(self.color(0xd3d8df))
                    .p_3()
                    .child(if self.screen == Screen::Settings {
                        button("return", "Back to inbox")
                            .on_click(cx.listener(|s, _, _, cx| s.show(Screen::Inbox, cx)))
                    } else {
                        button("config", "Settings")
                            .ghost()
                            .on_click(cx.listener(|s, _, _, cx| s.show(Screen::Settings, cx)))
                    }),
            )
    }
    fn avatar(
        &self,
        entry: Option<&cards::Entry>,
        initials: String,
        size: f32,
        selected: bool,
    ) -> Div {
        let base = div()
            .flex_shrink_0()
            .size(px(size))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .overflow_hidden();
        if let Some(image) = entry.and_then(|e| e.image.clone()) {
            return base.child(img(image).size(px(size)).rounded_full());
        }
        let initials = entry
            .map(|e| {
                e.card
                    .name
                    .split_whitespace()
                    .take(2)
                    .filter_map(|w| w.chars().next())
                    .collect::<String>()
                    .to_uppercase()
            })
            .filter(|i| !i.is_empty())
            .or_else(|| {
                Some(initials).filter(|i| i.chars().all(char::is_alphabetic) && !i.is_empty())
            });
        let base = base
            .bg(self.color(if selected { 0x467ed3 } else { 0xa2a2a7 }))
            .text_color(rgb(0xffffff))
            .font_weight(FontWeight::SEMIBOLD);
        // No name to abbreviate: show a person, as Messages does for unknown numbers.
        match initials {
            Some(letters) => base.child(letters),
            None => base.child(Icon::new(IconName::User).size(px(size * 0.55))),
        }
    }
    fn edit_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self
            .threads
            .iter()
            .find(|t| Some(&t.key) == self.selected.as_ref())
        else {
            return;
        };
        let card = t
            .contact
            .as_ref()
            .and_then(|c| self.cards.get(c))
            .map(|e| e.card.clone())
            .unwrap_or_else(|| cards::Card {
                phones: vec![cards::Labeled {
                    label: "mobile".into(),
                    value: t.title.clone(),
                }],
                ..Default::default()
            });
        let values = [card.name, card.org, card.title, card.note];
        for (field, value) in self.card_fields.clone().iter().zip(values) {
            field.update(cx, |i, cx| i.set_value(value, window, cx));
        }
        self.phone_rows.clear();
        self.email_rows.clear();
        self.card_photo = None;
        for item in &card.phones {
            self.add_row(true, item, window, cx);
        }
        for item in &card.emails {
            self.add_row(false, item, window, cx);
        }
        self.card_editing = true;
        cx.notify();
    }
    /// Adds a label/value pair to the phone or email list in the contact editor.
    fn add_row(
        &mut self,
        phone: bool,
        item: &cards::Labeled,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if (if phone {
            &self.phone_rows
        } else {
            &self.email_rows
        })
        .len()
            >= 10
        {
            return;
        }
        let (label_hint, value_hint) = if phone {
            ("mobile", "+1 555 0100")
        } else {
            ("home", "name@example.com")
        };
        let label = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(label_hint)
                .default_value(item.label.clone())
        });
        let value = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(value_hint)
                .default_value(item.value.clone())
        });
        for field in [&label, &value] {
            cx.subscribe(
                field,
                |_, _, event: &gpui_kit::component::input::InputEvent, cx| {
                    if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                        cx.notify()
                    }
                },
            )
            .detach();
        }
        if phone {
            self.phone_rows.push((label, value));
        } else {
            self.email_rows.push((label, value));
        }
        cx.notify();
    }
    fn save_card(&mut self, reset: bool, cx: &mut Context<Self>) {
        let (Some(key), Some(contact)) = (
            self.session_key.clone(),
            self.threads
                .iter()
                .find(|t| Some(&t.key) == self.selected.as_ref())
                .and_then(|t| t.contact.clone()),
        ) else {
            self.notice = "This conversation can't store contact details.".into();
            cx.notify();
            return;
        };
        let card = (!reset).then(|| {
            let read = |i: usize| self.card_fields[i].read(cx).value().trim().to_string();
            let rows = |rows: &[(Entity<InputState>, Entity<InputState>)], fallback: &str| {
                rows.iter()
                    .map(|(label, value)| cards::Labeled {
                        label: Some(label.read(cx).value().trim().to_string())
                            .filter(|l| !l.is_empty())
                            .unwrap_or_else(|| fallback.into()),
                        value: value.read(cx).value().trim().to_string(),
                    })
                    .filter(|l| !l.value.is_empty())
                    .collect::<Vec<_>>()
            };
            cards::Card {
                name: read(0),
                org: read(1),
                title: read(2),
                phones: rows(&self.phone_rows, "mobile"),
                emails: rows(&self.email_rows, "email"),
                note: read(3),
                photo: match &self.card_photo {
                    Some(choice) => choice.clone(),
                    None => self.cards.get(&contact).and_then(|e| e.card.photo.clone()),
                },
            }
        });
        let saved = match (cards::envelope(&key, card.as_ref()), self.api()) {
            (Err(e), _) => Err(e),
            (Ok(envelope), _) if self.hosted.is_some() => {
                self.hosted_seen = None;
                self.hosted
                    .as_ref()
                    .map(|h| h.save_card(&contact, envelope))
                    .unwrap_or(Ok(()))
                    .map_err(|_| "Could not save this contact.")
            }
            (Ok(_), None) => Err("Start the archive service to save contacts."),
            (Ok(envelope), Some(api)) => api
                .save_card(&contact, envelope)
                .map_err(|_| "Could not save this contact."),
        };
        match saved {
            Ok(()) => {
                self.card_editing = false;
                self.notice = if reset {
                    "Showing your phone's details."
                } else {
                    "Contact saved."
                }
                .into();
                self.refresh();
            }
            Err(e) => self.notice = e.into(),
        }
        cx.notify();
    }
    /// Queues the typed reply to send later, like BlueBubbles' scheduled messages. pSMS for Mac
    /// sends it from the outbox when it is due, even if this window is closed.
    fn schedule_reply(&mut self, at: i64, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.reply.read(cx).value().trim().to_string();
        let to = if self.composing {
            Some(self.new_to.read(cx).value().trim().to_string())
        } else {
            self.reply_target()
        };
        let Some(to) = to.filter(|t| !t.is_empty()) else {
            return;
        };
        if text.is_empty() {
            self.notice = "Type a message to schedule.".into();
            return;
        }
        let queued = match (self.files_source(), &self.hosted) {
            (Some((mac_messages::Inbox::Hosted(_), key)), Some(h)) => {
                mac_messages::seal_json(&key, &serde_json::json!({"to": to, "body": text}))
                    .ok_or("Could not seal the text.".to_string())
                    .and_then(|envelope| {
                        h.call(
                            reqwest::Method::POST,
                            "/outbox",
                            Some(serde_json::json!({"envelope": envelope, "send_at": at})),
                        )
                    })
            }
            _ => match self.api() {
                Some(api) => api
                    .call(
                        reqwest::Method::POST,
                        "/outbox",
                        Some(serde_json::json!({"to": to, "body": text, "send_at": at})),
                    )
                    .map_err(|_| "Could not schedule this text.".to_string()),
                None => Err("Start the archive service to schedule texts.".to_string()),
            },
        };
        self.later_open = false;
        match queued {
            Ok(_) => {
                self.notice = format!(
                    "Scheduled for {}.",
                    archive::times(&self.db, at)
                        .map(|(t, _)| t)
                        .unwrap_or_default()
                );
                self.composing = false;
                self.reply.update(cx, |i, cx| i.set_value("", window, cx));
            }
            Err(e) => self.notice = e,
        }
        cx.notify()
    }
    /// The recipient of the open conversation: a group's Messages chat, or a person's number.
    fn reply_target(&self) -> Option<String> {
        self.threads
            .iter()
            .find(|t| Some(&t.key) == self.selected.as_ref())
            .map(|t| {
                t.chat
                    .as_ref()
                    .filter(|(_, d)| d["group"] == true)
                    .and_then(|(_, d)| d["identifier"].as_str())
                    .map(String::from)
                    .unwrap_or_else(|| t.title.clone())
            })
    }
    /// Sends a photo or file through Messages. With Messages on this Mac turned on, its copy
    /// comes back into the archive like any other.
    fn send_attachment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(to) = self.reply_target() else {
            return;
        };
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Send".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |s, cx| {
                s.sending = true;
                cx.notify()
            });
            let sent = cx
                .background_executor()
                .spawn(async move { replies::send_file(&to, &path) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.sending = false;
                s.notice = match sent {
                    Ok(()) if mac_messages::mode(&s.db) == mac_messages::Mode::Off => {
                        "Sent. Turn on Settings → Messages on this Mac to keep files you send."
                            .into()
                    }
                    Ok(()) => "Sent.".into(),
                    Err(e) => e,
                };
                cx.notify()
            });
        })
        .detach();
    }
    fn choose_photo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose photo".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let photo = cx
                .background_executor()
                .spawn(async move { cards::photo_from_file(&path) })
                .await;
            let _ = this.update(cx, |s, cx| {
                match photo {
                    Ok(photo) => s.card_photo = Some(Some(photo)),
                    Err(e) => s.notice = e.into(),
                }
                cx.notify()
            });
        })
        .detach();
    }
    /// Saves a fresh copy of the recovery kit while the archive is unlocked.
    fn save_kit(&mut self, cx: &mut Context<Self>) {
        let Some(entropy) = self.session_key.as_ref().and_then(|k| {
            (k.len() == 32 && k.bytes().all(|b| b.is_ascii_hexdigit())).then(|| {
                let mut out = [0u8; 16];
                for (i, b) in out.iter_mut().enumerate() {
                    *b = u8::from_str_radix(&k[i * 2..i * 2 + 2], 16).unwrap_or_default();
                }
                out
            })
        }) else {
            self.notice = if self.session_key.as_ref().is_some_and(|key| key.len() == 64) {
                "Keep your original 24-word kit. This device holds only the derived SMS key."
            } else {
                "Unlock with your recovery words to save a recovery kit."
            }
            .into();
            cx.notify();
            return;
        };
        let folder = dirs_downloads();
        let target = cx.prompt_for_new_path(&folder, Some("pVault-Recovery-Kit.pdf"));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = target.await else {
                return;
            };
            let pdf = recovery::printable(&entropy, "this computer", None);
            let saved = std::fs::write(&path, pdf).is_ok();
            let _ = this.update(cx, |s, cx| {
                s.notice = if saved {
                    "Recovery kit saved. Keep it private."
                } else {
                    "Could not save the recovery kit."
                }
                .into();
                cx.notify()
            });
        })
        .detach();
    }
    fn contact_panel(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let thread = self
            .threads
            .iter()
            .find(|t| Some(&t.key) == self.selected.as_ref());
        let entry = thread
            .and_then(|t| t.contact.as_ref())
            .and_then(|c| self.cards.get(c));
        let card = entry.map(|e| e.card.clone()).unwrap_or_default();
        let fallback = thread.map(|t| t.title.clone()).unwrap_or_default();
        let name = if card.name.is_empty() {
            fallback.clone()
        } else {
            card.name.clone()
        };
        let editable = thread.is_some_and(|t| t.contact.is_some())
            && self.session_key.is_some()
            && !self.external;
        let mut panel = div()
            .id("contact-panel")
            .v_flex()
            .w(px(300.))
            .h_full()
            .flex_shrink_0()
            .overflow_y_scroll()
            .p_4()
            .gap_3()
            .bg(self.color(0xffffff))
            .border_l_1()
            .border_color(self.color(0xdce0e5))
            .child(
                div()
                    .h_flex()
                    .justify_between()
                    .child(
                        Button::new("card-close")
                            .icon(IconName::Close)
                            .ghost()
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.card_open = false;
                                s.card_editing = false;
                                cx.notify()
                            })),
                    )
                    .when(editable && !self.card_editing, |d| {
                        d.child(
                            Button::new("card-edit")
                                .label("Edit")
                                .on_click(cx.listener(|s, _, w, cx| s.edit_card(w, cx))),
                        )
                    }),
            );
        if self.card_editing {
            let draft = cards::Card {
                name: self.card_fields[0].read(cx).value().to_string(),
                photo: match &self.card_photo {
                    Some(choice) => choice.clone(),
                    None => card.photo.clone(),
                },
                ..Default::default()
            };
            let preview = cards::Entry {
                image: cards::preview(&draft),
                card: draft,
                edited: false,
                from_phone: false,
            };
            panel = panel.child(
                div()
                    .v_flex()
                    .items_center()
                    .gap_2()
                    .child(self.avatar(Some(&preview), name.chars().take(1).collect(), 72., false))
                    .child(
                        div()
                            .h_flex()
                            .gap_1()
                            .child(
                                Button::new("photo-choose")
                                    .ghost()
                                    .label("Choose photo…")
                                    .on_click(cx.listener(|s, _, w, cx| s.choose_photo(w, cx))),
                            )
                            .when(preview.card.photo.is_some(), |d| {
                                d.child(
                                    Button::new("photo-remove")
                                        .ghost()
                                        .label("Remove photo")
                                        .on_click(cx.listener(|s, _, _, cx| {
                                            s.card_photo = Some(None);
                                            cx.notify()
                                        })),
                                )
                            }),
                    ),
            );
            for (label, field) in ["Name", "Company", "Job title"]
                .iter()
                .zip(self.card_fields.iter())
            {
                panel = panel.child(
                    div()
                        .v_flex()
                        .gap_1()
                        .child(self.caption(*label))
                        .child(Input::new(field)),
                );
            }
            for (phone, title) in [(true, "Phone numbers"), (false, "Emails")] {
                let rows = if phone {
                    &self.phone_rows
                } else {
                    &self.email_rows
                };
                let mut group = div().v_flex().gap_1().child(self.caption(title));
                for (i, (label, value)) in rows.iter().enumerate() {
                    group = group.child(
                        div()
                            .h_flex()
                            .gap_1()
                            .child(div().w(px(84.)).child(Input::new(label)))
                            .child(div().flex_1().min_w_0().child(Input::new(value)))
                            .child(
                                Button::new((
                                    if phone {
                                        "phone-remove"
                                    } else {
                                        "email-remove"
                                    },
                                    i,
                                ))
                                .icon(IconName::Close)
                                .ghost()
                                .on_click(cx.listener(
                                    move |s, _, _, cx| {
                                        let rows = if phone {
                                            &mut s.phone_rows
                                        } else {
                                            &mut s.email_rows
                                        };
                                        if i < rows.len() {
                                            rows.remove(i);
                                        }
                                        cx.notify()
                                    },
                                )),
                            ),
                    );
                }
                group = group.child(
                    Button::new(if phone { "phone-add" } else { "email-add" })
                        .icon(IconName::Plus)
                        .ghost()
                        .label(if phone {
                            "Add phone number"
                        } else {
                            "Add email"
                        })
                        .on_click(cx.listener(move |s, _, w, cx| {
                            let label = if phone { "mobile" } else { "home" };
                            s.add_row(
                                phone,
                                &cards::Labeled {
                                    label: label.into(),
                                    value: String::new(),
                                },
                                w,
                                cx,
                            )
                        })),
                );
                panel = panel.child(group);
            }
            panel = panel
                .child(div().v_flex().gap_1().child(self.caption("Notes")).child(Input::new(&self.card_fields[3])))
                .child(self.caption("Labels can be anything, like mobile, work or a custom tag. Saved encrypted with your archive key."))
                .child(
                    div()
                        .h_flex()
                        .gap_2()
                        .child(Button::new("card-cancel").label("Cancel").ghost().on_click(cx.listener(|s, _, _, cx| {
                            s.card_editing = false;
                            cx.notify()
                        })))
                        .child(Button::new("card-save").label("Save").primary().on_click(cx.listener(|s, _, _, cx| s.save_card(false, cx)))),
                )
                .when(entry.is_some_and(|e| e.edited && e.from_phone), |d| {
                    d.child(Button::new("card-reset").label("Use phone details").ghost().on_click(cx.listener(|s, _, _, cx| s.save_card(true, cx))))
                });
            return panel;
        }
        panel = panel.child(
            div()
                .v_flex()
                .items_center()
                .gap_1()
                .child(self.avatar(entry, name.chars().take(1).collect(), 88., false))
                .child(
                    div()
                        .text_xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(self.color(INK))
                        .child(name),
                )
                .when(!card.org.is_empty() || !card.title.is_empty(), |d| {
                    d.child(
                        self.caption(
                            [card.title.clone(), card.org.clone()]
                                .into_iter()
                                .filter(|v| !v.is_empty())
                                .collect::<Vec<_>>()
                                .join(" · "),
                        ),
                    )
                }),
        );
        let phones = if card.phones.is_empty() && fallback.chars().any(|c| c.is_ascii_digit()) {
            vec![cards::Labeled {
                label: "phone".into(),
                value: fallback,
            }]
        } else {
            card.phones.clone()
        };
        let mut fields = div()
            .v_flex()
            .rounded_xl()
            .bg(self.color(0xf3f4f6))
            .overflow_hidden();
        let mut any = false;
        for cards::Labeled { label, value } in phones.iter().chain(card.emails.iter()) {
            fields = fields.child(
                div()
                    .v_flex()
                    .px_3()
                    .py_2()
                    .when(any, |d| d.border_t_1().border_color(self.color(0xdce0e5)))
                    .child(self.caption(label.clone()))
                    .child(
                        div()
                            .text_color(rgb(if self.dark { 0x4ea1ff } else { 0x0a7cff }))
                            .child(value.clone()),
                    ),
            );
            any = true;
        }
        if any {
            panel = panel.child(fields);
        }
        if !card.note.is_empty() {
            panel = panel.child(
                div()
                    .text_sm()
                    .text_color(self.color(INK))
                    .child(card.note.clone()),
            );
        }
        panel.child(self.caption(match entry {
            Some(e) if e.edited => "Edited by you.",
            Some(_) => "From your iPhone's contacts.",
            None if self.session_key.is_none() => "Unlock the archive to see contact details.",
            None => "No contact details yet.",
        }))
    }
    fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.key.read(cx).value().to_string();
        let Ok(key) = recovery::key_from_backup(&key) else {
            self.notice =
                "Enter the recovery words from your recovery kit or your original archive key."
                    .into();
            cx.notify();
            return;
        };
        self.use_key(key, window, cx);
    }
    /// Unlocks with the recovery kit PDF instead of typing the words.
    fn unlock_with_kit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let epoch = self.vault_epoch();
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open recovery kit".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picked
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
                .and_then(|paths| paths.into_iter().next())
            else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    let bytes = std::fs::read(&path).map_err(|_| "Could not open that file.")?;
                    kit::words_from_kit(&bytes)
                })
                .await;
            let _ = this.update_in(cx, |s, window, cx| match result {
                _ if s.vault_epoch() != epoch => (),
                Ok(words) if s.awaiting_cloud_kit() => {
                    s.unlock_cloud(keepassxcr::zeroize::Zeroizing::new(words), window, cx)
                }
                Ok(words) => match recovery::key_from_backup(&words) {
                    Ok(key) => s.use_key(key, window, cx),
                    Err(e) => {
                        s.notice = e.into();
                        cx.notify();
                    }
                },
                Err(e) => {
                    s.notice = e.into();
                    cx.notify()
                }
            });
        })
        .detach();
    }
    fn complete_hosted_link(
        &mut self,
        checked: Result<relay::Relay, String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match checked.and_then(|r| relay::save(&self.db, &r).map(|_| r).map_err(String::from)) {
            Ok(r) => {
                self.pending_hosted = None;
                self.session_key = Some(r.key().to_string());
                self.hosted = Some(Arc::new(r));
                self.hosted_seen = None;
                self.external_page = None;
                self.threads.clear();
                self.hosted_cards.clear();
                self.hosted_chats.clear();
                self.key.update(cx, |i, cx| i.set_value("", w, cx));
                self.unlock_box = true;
                self.notice.clear();
            }
            Err(e) => self.notice = e,
        }
    }
    fn use_key(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
        // Finishing "Use my papamo.dev inbox": check the words against that inbox, then keep the
        // connection in the Keychain like Reply from anywhere does.
        let epoch = self.vault_epoch();
        if let Some(token) = self.pending_hosted.clone() {
            self.notice = "Opening your papamo.dev inbox…".into();
            cx.notify();
            cx.spawn_in(window, async move |this, cx| {
                let checked = cx
                    .background_executor()
                    .spawn(async move { relay::Relay::check(relay::HOSTED, &token, &key) })
                    .await;
                let _ = this.update_in(cx, |s, window, cx| {
                    if s.vault_epoch() == epoch {
                        s.complete_hosted_link(checked, window, cx);
                    }
                    cx.notify()
                });
            })
            .detach();
            return;
        }
        if !self.archive_matches(&key) {
            self.notice =
                "These recovery words could not unlock this archive. Check the kit and try again."
                    .into();
            cx.notify();
            return;
        }
        self.session_key = Some(key);
        self.key.update(cx, |i, cx| i.set_value("", window, cx));
        self.unlock_box = true;
        self.notice = "Archive key loaded for this window.".into();
        self.refresh();
        cx.notify();
    }
    fn inbox(&self, cx: &mut Context<Self>) -> Div {
        let thread = self
            .threads
            .iter()
            .find(|t| Some(&t.key) == self.selected.as_ref());
        let mut pane = div()
            .v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(self.color(0xffffff));
        if self.show_upsell() {
            pane = pane.child(self.upsell_banner(cx));
        }
        if let Some(banner) = self.health_banner(cx) {
            pane = pane.child(banner);
        }
        if self.composing {
            return self.compose_view(pane, cx);
        }
        pane = pane.child(self.conversation_bar(thread, cx));
        pane = match thread {
            Some(t) => pane.child(self.conversation(t, cx)),
            None => pane.child(self.empty_inbox(cx)),
        };
        pane.child(self.reply_bar(thread, cx))
    }
    fn compose_view(&self, pane: Div, cx: &mut Context<Self>) -> Div {
        pane.child(
            div()
                .h_flex()
                .items_center()
                .gap_3()
                .px_5()
                .py_3()
                .bg(self.color(0xf9fafb))
                .border_b_1()
                .border_color(self.color(0xdce0e5))
                .child(div().font_weight(FontWeight::SEMIBOLD).child("To:"))
                .child(div().flex_1().child(Input::new(&self.new_to)))
                .child(
                    Button::new("compose-cancel")
                        .label("Cancel")
                        .ghost()
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.composing = false;
                            cx.notify()
                        })),
                ),
        )
        .child(
            div()
                .flex_1()
                .p_5()
                .text_color(self.color(MUTED))
                .child("Your Mac sends this through Messages, as a text from your phone number."),
        )
        .child(
            div()
                .border_t_1()
                .border_color(self.color(0xdce0e5))
                .p_3()
                .child(
                    div()
                        .h_flex()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&self.reply)))
                        .child(
                            Button::new("compose-send")
                                .primary()
                                .label(if self.sending { "Sending…" } else { "Send" })
                                .disabled(self.sending)
                                .on_click(cx.listener(|s, _, w, cx| s.send_reply(w, cx))),
                        ),
                ),
        )
    }
    /// The contact's name and photo above the conversation, and a way to unlock it.
    fn conversation_bar(&self, thread: Option<&Thread>, cx: &mut Context<Self>) -> Div {
        let entry = thread
            .and_then(|t| t.contact.as_ref())
            .and_then(|c| self.cards.get(c));
        let title = entry
            .map(|e| e.card.name.clone())
            .filter(|n| !n.is_empty())
            .or_else(|| thread.map(|t| t.title.clone()))
            .unwrap_or_else(|| "Inbox".into());
        let can_open = thread.is_some_and(|t| !t.items[0].locked);
        div()
            .h_flex()
            .items_center()
            .justify_between()
            .px_5()
            .py_3()
            .bg(self.color(0xf9fafb))
            .border_b_1()
            .border_color(self.color(0xdce0e5))
            .child(
                div()
                    .id("contact-open")
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .when(can_open, |d| {
                        d.cursor_pointer()
                            .hover(|d| d.bg(rgb(if self.dark { 0x2c2f36 } else { 0xeceff3 })))
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.card_open = !s.card_open;
                                s.card_editing = false;
                                cx.notify()
                            }))
                    })
                    .child(self.avatar(entry, title.chars().take(1).collect(), 30., false))
                    .child(
                        div()
                            .text_lg()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .when(can_open, |d| d.child(self.caption("›"))),
            )
            .when(self.needs_archive_connection(), |bar| {
                bar.child(
                    button("unlock-switch", "Connect archive").on_click(cx.listener(
                        |s, _, _, cx| {
                            s.unlock_box = true;
                            s.notice.clear();
                            cx.notify();
                        },
                    )),
                )
            })
    }
    fn conversation(&self, t: &Thread, cx: &mut Context<Self>) -> Stateful<Div> {
        let shown = (Some(t.key.clone()), t.items.len());
        if *self.reading_shown.borrow() != shown {
            *self.reading_shown.borrow_mut() = shown;
            self.reading_scroll.scroll_to_bottom();
        }
        let mut feed = div()
            .id("reading-pane")
            .v_flex()
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&self.reading_scroll)
            .p_6()
            .gap_4();
        for (i, m) in t.items.iter().rev().enumerate() {
            feed = feed.child(self.message(t, i, m, cx));
        }
        feed
    }
    fn message(&self, t: &Thread, i: usize, m: &archive::Mail, cx: &mut Context<Self>) -> Div {
        let actions = self.message_actions(i, m, cx);
        // Replies from this computer sit on the right in blue, as in Messages.
        let outgoing = m.outgoing;
        let mut column = div()
            .v_flex()
            .when(outgoing, |d| d.items_end())
            .when(!outgoing, |d| d.items_start())
            .gap_1()
            .child(actions);
        // In a group chat, who said it.
        if let Some(from) = &m.from {
            let name = self.contact_name(from);
            column = column.child(self.caption(name));
        }
        // The message this one replies to, quoted.
        if let Some(quoted) = m
            .reply_to
            .as_ref()
            .and_then(|r| t.items.iter().find(|x| &x.id == r))
        {
            column = column.child(self.quote(quoted));
        }
        // Photos inline; other files as a button that saves them.
        for index in 0..m.files.len() {
            column = column.child(self.attachment(i, m, index, cx));
        }
        if let Some(bubble) = self.bubble(m) {
            column = column.child(bubble);
        }
        if m.edited {
            column = column.child(self.caption("Edited"));
        }
        // Tapbacks, as Messages shows them under the bubble.
        if !m.reactions.is_empty() {
            column = column.child(self.caption(self.reactions(m)));
        }
        column
    }
    /// The name on the contact card for a phone number or email, or the address itself.
    fn contact_name(&self, address: &str) -> String {
        self.session_key
            .as_ref()
            .map(|k| replies::contact_id(address, k))
            .and_then(|c| self.cards.get(&c))
            .map(|e| e.card.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| address.to_owned())
    }
    /// Stars or unstars a message wherever the shown inbox keeps it.
    fn set_star(&mut self, id: &str, starred: bool) -> bool {
        if self.external {
            setup::cli(&self.path)
                .and_then(|mut cmd| {
                    cmd.args(["storage", "desktop-star", id, &(starred).to_string()])
                        .output()
                })
                .is_ok_and(|out| out.status.success())
        } else if let Some(hosted) = &self.hosted {
            let done = hosted.star(id, starred).is_ok();
            self.hosted_seen = None;
            done
        } else {
            self.api().is_some_and(|api| api.star(id, starred).is_ok())
        }
    }
    fn message_actions(&self, i: usize, m: &archive::Mail, cx: &mut Context<Self>) -> Div {
        let id = m.id.clone();
        let starred = m.starred;
        let mut actions = div()
            .h_flex()
            .items_center()
            .gap_2()
            .child(self.caption(m.time.clone()))
            .child(
                Button::new(("star", i))
                    .icon(if starred {
                        IconName::StarOff
                    } else {
                        IconName::Star
                    })
                    .ghost()
                    .label(if starred { "Unstar" } else { "Star" })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if !s.set_star(&id, !starred) {
                            s.notice = "Could not change this star.".into()
                        }
                        s.refresh();
                        cx.notify()
                    })),
            );
        if m.pgp {
            let text = m.text.clone();
            actions = actions.child(
                Button::new(("copy", i))
                    .icon(IconName::Copy)
                    .ghost()
                    .label("Copy ciphertext")
                    .on_click(cx.listener(move |s, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                        s.notice = "Ciphertext copied.".into();
                        cx.notify()
                    })),
            )
        }
        actions
    }
    fn quote(&self, quoted: &archive::Mail) -> Div {
        let line: String = quoted.text.chars().take(80).collect();
        div()
            .max_w(px(520.))
            .px_3()
            .border_l_2()
            .border_color(self.color(0xd3d8df))
            .text_sm()
            .text_color(self.color(MUTED))
            .child(format!("↪ {line}"))
    }
    fn attachment(
        &self,
        i: usize,
        m: &archive::Mail,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (mime, name, left_out) = &m.files[index];
        if *left_out {
            return self
                .caption(format!("{name} was too large to copy."))
                .into_any_element();
        }
        if mime.starts_with("image/") {
            self.want_photo(&m.id, index, mime, cx);
            return self.photo(&m.id, index).into_any_element();
        }
        let (id, name) = (m.id.clone(), name.clone());
        Button::new(("file", i * 16 + index))
            .icon(IconName::ArrowDown)
            .label(format!("Save {name}"))
            .on_click(cx.listener(move |s, _, _, cx| {
                s.save_file(id.clone(), index, name.clone(), cx);
                cx.notify()
            }))
            .into_any_element()
    }
    fn photo(&self, id: &str, index: usize) -> Div {
        let photo = self
            .photos
            .borrow()
            .get(&(id.to_owned(), index))
            .cloned()
            .flatten();
        match photo {
            Some(image) => div()
                .rounded_xl()
                .overflow_hidden()
                .child(img(image).max_w(px(320.)).max_h(px(320.))),
            None => div()
                .w(px(220.))
                .h(px(150.))
                .rounded_xl()
                .bg(self.color(0xe9eaee))
                .flex()
                .items_center()
                .justify_center()
                .text_color(self.color(MUTED))
                .child("Opening photo…"),
        }
    }
    /// The message's text, unless it only carries files.
    fn bubble(&self, m: &archive::Mail) -> Option<Div> {
        let outgoing = m.outgoing;
        let text = if m.locked {
            if m.pgp {
                "Encrypted with OpenPGP".into()
            } else {
                "This message is encrypted.".into()
            }
        } else {
            m.text.clone()
        };
        if text.trim().is_empty() && !m.files.is_empty() {
            return None;
        }
        Some(
            div()
                .max_w(px(520.))
                .px_4()
                .py_2()
                .rounded_xl()
                .when(outgoing, |d| d.bg(rgb(0x0a7cff)).text_color(rgb(0xffffff)))
                .when(!outgoing, |d| d.bg(self.color(0xe9eaee)))
                .child(text),
        )
    }
    fn reactions(&self, m: &archive::Mail) -> String {
        m.reactions
            .iter()
            .map(|(kind, who)| {
                let who = if who == "me" {
                    "You".to_string()
                } else {
                    self.contact_name(who)
                };
                format!("{} {who}", archive::reaction_emoji(kind))
            })
            .collect::<Vec<_>>()
            .join(" · ")
    }
    fn empty_inbox(&self, cx: &mut Context<Self>) -> Div {
        div()
            .v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .p_5()
            .child(img(self.logo.clone()).size(px(60.)))
            .child(self.heading(if self.starred {
                "No starred messages"
            } else {
                "Your inbox is ready"
            }))
            .child(self.caption(if self.starred {
                "Star a message to find it here."
            } else {
                "Messages appear here when a connected device sends them."
            }))
            .child(
                button("connect", "Connect a phone")
                    .on_click(cx.listener(|s, _, _, cx| s.open_setup(cx))),
            )
    }
    fn can_reply(&self, thread: Option<&Thread>) -> bool {
        replies::SUPPORTED
            && self.session_key.is_some()
            && !self.external
            && thread.is_some_and(|t| {
                !t.items[0].locked
                    && (t.title.chars().any(|c| c.is_ascii_digit() || c == '@')
                        || t.chat
                            .as_ref()
                            .is_some_and(|(_, d)| d["identifier"].is_string()))
            })
    }
    fn reply_hint(&self) -> &'static str {
        if !replies::SUPPORTED {
            "Replies need pVault for Mac, which sends through the Messages app."
        } else if self.session_key.is_none() {
            "Unlock the archive to reply."
        } else {
            "Choose a conversation with a phone number to reply."
        }
    }
    fn reply_bar(&self, thread: Option<&Thread>, cx: &mut Context<Self>) -> Div {
        let can_reply = self.can_reply(thread);
        div()
            .border_t_1()
            .border_color(self.color(0xdce0e5))
            .p_3()
            .child(if can_reply {
                self.reply_controls(cx)
            } else {
                div()
                    .rounded_full()
                    .bg(self.color(0xf3f4f6))
                    .px_4()
                    .py_2()
                    .text_color(self.color(MUTED))
                    .child(self.reply_hint())
            })
            .when(can_reply && self.later_open, |d| {
                d.child(self.send_later(cx))
            })
    }
    fn reply_controls(&self, cx: &mut Context<Self>) -> Div {
        div()
            .h_flex()
            .gap_2()
            .child(
                Button::new("reply-attach")
                    .icon(IconName::Plus)
                    .ghost()
                    .tooltip("Send a photo or file")
                    .disabled(self.sending)
                    .on_click(cx.listener(|s, _, w, cx| s.send_attachment(w, cx))),
            )
            .child(div().flex_1().child(Input::new(&self.reply)))
            .child(
                Button::new("reply-later")
                    .label("Later")
                    .ghost()
                    .disabled(self.sending)
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.later_open = !s.later_open;
                        cx.notify()
                    })),
            )
            .child(
                Button::new("reply-send")
                    .primary()
                    .label(if self.sending { "Sending…" } else { "Send" })
                    .disabled(self.sending)
                    .on_click(cx.listener(|s, _, w, cx| s.send_reply(w, cx))),
            )
    }
    fn send_later(&self, cx: &mut Context<Self>) -> Div {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or_default();
        // Local times for tonight and tomorrow morning, from the archive's clock.
        let local = |sql: &str| -> i64 {
            self.db
                .query_row(sql, [], |r| r.get(0))
                .unwrap_or(now + 3600)
        };
        let tonight = local(
            "SELECT CASE WHEN strftime('%H','now','localtime') < '20' THEN unixepoch(date('now','localtime')||' 20:00','utc') ELSE unixepoch(date('now','localtime','+1 day')||' 20:00','utc') END",
        );
        let morning = local("SELECT unixepoch(date('now','localtime','+1 day')||' 09:00','utc')");
        let choice = |id: &'static str, label: &'static str, at: i64| {
            Button::new(id)
                .label(label)
                .on_click(cx.listener(move |s, _, w, cx| s.schedule_reply(at, w, cx)))
        };
        div()
            .h_flex()
            .gap_2()
            .mt_2()
            .child(self.caption("Send later:"))
            .child(choice("later-hour", "In 1 hour", now + 3600))
            .child(choice("later-tonight", "Tonight, 8 PM", tonight))
            .child(choice("later-morning", "Tomorrow, 9 AM", morning))
    }
    /// Sends the typed reply through Messages, then keeps a sealed copy in this archive.
    fn send_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.reply.read(cx).value().trim().to_string();
        let to = if self.composing {
            let to = self.new_to.read(cx).value().trim().to_string();
            if !to.chars().any(|c| c.is_ascii_digit() || c == '@') {
                self.notice = "Enter a phone number or email address to text.".into();
                cx.notify();
                return;
            }
            Some(to)
        } else {
            // A group chat from Messages goes to its chat; a person to their number.
            self.threads
                .iter()
                .find(|t| Some(&t.key) == self.selected.as_ref())
                .map(|t| {
                    t.chat
                        .as_ref()
                        .filter(|(_, d)| d["group"] == true)
                        .and_then(|(_, d)| d["identifier"].as_str())
                        .map(String::from)
                        .unwrap_or_else(|| t.title.clone())
                })
        };
        let (Some(key), Some(to)) = (self.session_key.clone(), to) else {
            return;
        };
        let new_thread = self.composing.then(|| to.clone());
        if text.is_empty() || self.sending {
            return;
        }
        // A papamo.dev inbox keeps the sent copy there; the local archive keeps it here.
        let hosted = self.hosted.clone();
        let api = self.api();
        if hosted.is_none() && api.is_none() {
            self.notice = "Start the archive service to send replies.".into();
            cx.notify();
            return;
        }
        self.sending = true;
        self.notice.clear();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let sent = cx
                .background_executor()
                .spawn(async move {
                    replies::send(&to, &text)?;
                    if replies::is_chat(&to) {
                        // Messages on this Mac stores the group's copy, linked to its chat.
                        return Ok(());
                    }
                    match (hosted, api) {
                        (Some(h), _) => h.store_sent(&to, &text).map_err(|_| {
                            "Sent, but could not save the reply in your inbox.".to_string()
                        }),
                        (None, Some(api)) => {
                            replies::store(&api, &key, &to, &text).map_err(String::from)
                        }
                        (None, None) => Ok(()),
                    }
                })
                .await;
            let _ = this.update_in(cx, |s, window, cx| {
                s.sending = false;
                match sent {
                    Ok(()) => {
                        s.notice = "Sent.".into();
                        if let Some(to) = new_thread {
                            s.composing = false;
                            s.selected = Some(to);
                        }
                        s.hosted_seen = None;
                        s.reply.update(cx, |i, cx| i.set_value("", window, cx));
                        s.refresh();
                    }
                    Err(e) => s.notice = e,
                }
                cx.notify()
            });
        })
        .detach();
    }
    /// The local archive's API, which every change goes through.
    fn api(&self) -> Option<api::Api> {
        if self.external || self.in_cloud() {
            return None;
        }
        api::Api::local(&self.path, &self.path)
    }
}
impl Dashboard {
    fn workspace_layout(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        if !self.workspace_open() {
            self.vault_view(window, cx)
        } else {
            match self.screen {
                Screen::Passwords | Screen::Authenticators => self.vault_view(window, cx),
                Screen::Setup => self.setup_view(cx),
                Screen::Inbox => div()
                    .h_flex()
                    .size_full()
                    .child(self.sidebar(cx))
                    .child(self.inbox(cx))
                    .when(self.card_open && self.selected.is_some(), |d| {
                        d.child(self.contact_panel(cx))
                    }),
                Screen::Settings => div()
                    .h_flex()
                    .size_full()
                    .child(self.sidebar(cx))
                    .child(self.settings_view(window.viewport_size().width >= px(1280.), cx)),
            }
        }
    }
}
/// A text to announce: its ID, sender, words, whether it is locked, and the sender's photo.
type FreshText = (String, String, String, bool, Option<(String, String)>);
/// Records that a text was announced. False when it already had been.
fn first_alert(db: &Connection, id: &str) -> bool {
    db.execute("INSERT OR IGNORE INTO desktop_alerted(id) VALUES(?1)", [id])
        .is_ok_and(|n| n == 1)
}
fn announce((id, name, text, locked, photo): FreshText, alerts: bool, codes: bool) {
    if let Some(code) = otp::code(&text).filter(|_| codes && !locked) {
        // Codes get their own notification with Copy and Type, on every system.
        otp::announce(&id, &name, &code);
    } else if !alerts || cfg!(target_os = "macos") {
        // On a Mac, Messages already notifies for every text.
    } else if locked {
        otp::alert(&id, "New text", "Unlock pVault to read it.", None);
    } else {
        let body: String = text.chars().take(180).collect();
        otp::alert(&id, &name, &body, photo.as_ref());
    }
}
impl Render for Dashboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.workspace_open();
        let layout = self.workspace_layout(window, cx);
        let mut root = div()
            .v_flex()
            .size_full()
            .bg(self.color(0xffffff))
            .text_color(self.color(INK))
            .capture_any_mouse_down(cx.listener(|s, _, _, _| s.touch_vault()))
            .capture_key_down(cx.listener(|s, _, _, _| s.touch_vault()))
            .on_scroll(cx.listener(|s, _, _, _| s.touch_vault()))
            .when(open, |root| root.child(self.tabs(cx)))
            .child(div().flex_1().min_h_0().child(layout));
        if open && let Some(version) = &self.update {
            root = root.child(
                div()
                    .h_flex()
                    .gap_3()
                    .px_4()
                    .py_2()
                    .items_center()
                    .child(format!("pVault {version} is ready to install."))
                    .child(
                        button("apply-update", "Restart to update")
                            .disabled(self.updating)
                            .on_click(cx.listener(|s, _, _, cx| s.apply_update(cx))),
                    ),
            );
        }
        if !self.notice.is_empty() && (open || self.vault_notice_visible()) {
            root = root.child(
                div()
                    .px_4()
                    .py_2()
                    .bg(self.color(0xe8f0ff))
                    .text_sm()
                    .child(self.notice.clone()),
            )
        }
        root
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Desktop shortcuts launch this GUI binary directly. The CLI owns archive initialization.
    if let Some(at_login) = launch::opened_directly() {
        launch::through_cli(at_login)?;
        return Ok(());
    }
    let mut args = std::env::args_os().skip(1);
    let settings = args.next().is_some_and(|s| s == "settings");
    let path = PathBuf::from(
        args.next()
            .ok_or("open this application using psms desktop or psms settings")?,
    );
    // One pSMS window per archive. A second launch asks the running one to come forward
    // (and open Settings if that's what was asked for), then quits.
    let show_request = launch::suffixed(&path, ".window.show");
    let instance = std::fs::File::create(launch::suffixed(&path, ".window.lock"))?;
    if instance.try_lock().is_err() {
        std::fs::write(
            &show_request,
            if settings { "settings" } else { "dashboard" },
        )?;
        return Ok(());
    }
    let _ = std::fs::remove_file(&show_request);
    launch::Startup::read(path, settings, show_request)?.run();
    Ok(())
}

/// The user's Downloads folder, or their home folder when it can't be found.
fn dirs_downloads() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let downloads = home.join("Downloads");
    if downloads.is_dir() { downloads } else { home }
}
