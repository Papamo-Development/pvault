mod cloud;
mod edit;
mod health;
mod icons;
mod onboarding;
mod portable;
mod sync_ui;
use super::*;
use crate::authenticator::Account;
use keepassxcr::{
    Credentials, Database, Entry, Group, KdbxFile, secrecy::ExposeSecret, zeroize::Zeroizing,
};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use uuid::Uuid;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

struct Row {
    icon: String,
    id: Uuid,
    group: Uuid,
    account: Option<Account>,
    title: String,
    user: String,
    url: String,
}

impl Row {
    fn matches(&self, auth: bool, query: &str) -> bool {
        (!auth || self.account.is_some())
            && (query.is_empty()
                || [&self.title, &self.user, &self.url]
                    .iter()
                    .any(|s| s.to_lowercase().contains(query)))
    }
}

struct Folder {
    id: Uuid,
    name: String,
    depth: usize,
    range: std::ops::Range<usize>,
}

enum Source {
    Local {
        local: pvault_store::LocalVault,
        credentials: Credentials,
    },
    Papamo(cloud::Cloud),
}
struct OpenVault {
    report: health::Report,
    icons: icons::Icons,
    source: Source,
    file: KdbxFile,
    rows: Vec<Row>,
    folders: Vec<Folder>,
    skipped: usize,
}

impl OpenVault {
    fn visible(&self, index: usize, auth: bool) -> bool {
        let row = &self.rows[index];
        if auth {
            row.account.is_some()
        } else {
            self.cloud().is_none_or(|c| row.group != c.group)
        }
    }
    fn load(path: PathBuf, credentials: Credentials) -> Result<Self, &'static str> {
        let (local, file) = pvault_store::LocalVault::open(&path, &credentials)?;
        Self::from_file(file, Source::Local { local, credentials })
    }
    fn cloud(&self) -> Option<&cloud::Cloud> {
        if let Source::Papamo(cloud) = &self.source {
            Some(cloud)
        } else {
            None
        }
    }
    fn from_file(file: KdbxFile, source: Source) -> Result<Self, &'static str> {
        let mut result = Self {
            source,
            file,
            rows: vec![],
            folders: vec![],
            skipped: 0,
            report: Default::default(),
            icons: Default::default(),
        };
        index(
            result.file.database.root(),
            result.file.database.meta().recycle_bin(),
            0,
            &mut result.rows,
            &mut result.folders,
            &mut result.skipped,
        );
        let mut identifiers = std::collections::HashSet::new();
        if !result
            .folders
            .iter()
            .map(|f| f.id)
            .chain(result.rows.iter().map(|r| r.id))
            .all(|id| identifiers.insert(id))
        {
            return Err("This vault contains duplicate identifiers. Repair it before opening.");
        }
        result.icons = icons::Icons::embedded(&result);
        Ok(result)
    }
}

fn make_entry(
    mut title: String,
    user: String,
    password: &str,
    link: &str,
    require_link: bool,
) -> Result<Entry, &'static str> {
    let link = link.trim();
    let account = Account::parse(link);
    if (require_link || !link.is_empty()) && account.is_none() {
        return Err("Enter a valid time-based setup link, including its secret.");
    }
    if title.trim().is_empty()
        && let Some(account) = &account
    {
        title = account.label.clone();
    }
    if title.trim().is_empty() || password.is_empty() && account.is_none() {
        return Err("Enter a title and password, or a time-based setup link.");
    }
    let mut entry = Entry::new(title);
    entry.set_username(user);
    entry.set_password(password.to_owned().into());
    if account.is_some() {
        entry.set_custom_field("otp".into(), link.into(), true);
    }
    Ok(entry)
}

fn display_names(entry: &Entry, account: Option<&Account>) -> (String, String) {
    let label = account.map_or("", |a| a.label.as_str());
    let (issuer, user) = label.split_once(':').unwrap_or((label, ""));
    let title = if entry.title().is_empty() || entry.title() == label {
        issuer.trim()
    } else {
        entry.title()
    };
    let user = if entry.username().is_empty() {
        user.trim()
    } else {
        entry.username()
    };
    (title.into(), user.into())
}

fn index(
    group: &Group,
    bin: Option<Uuid>,
    depth: usize,
    rows: &mut Vec<Row>,
    folders: &mut Vec<Folder>,
    skipped: &mut usize,
) {
    if depth > 0 && Some(group.uuid()) == bin {
        return;
    }
    let slot = folders.len();
    folders.push(Folder {
        id: group.uuid(),
        name: group.name().into(),
        depth,
        range: rows.len()..rows.len(),
    });
    for entry in group.entries() {
        let uri = entry.custom_fields().get("otp");
        let account = uri.map(|v| v.as_str()).and_then(Account::parse);
        if uri.is_some() && account.is_none() {
            *skipped += 1;
        }
        let (title, user) = display_names(entry, account.as_ref());
        rows.push(Row {
            icon: icons::icon_id(entry),
            id: entry.uuid(),
            group: group.uuid(),
            account,
            title,
            user,
            url: entry.url().into(),
        });
    }
    for child in group.groups() {
        index(child, bin, depth + 1, rows, folders, skipped);
    }
    folders[slot].range.end = rows.len();
}

#[derive(Default)]
pub(super) struct VaultView {
    health_open: bool,
    opened: Option<OpenVault>,
    selected: Option<usize>,
    folder: usize,
    path: Option<PathBuf>,
    create: bool,
    editing: bool,
    edit_id: Option<Uuid>,
    adding_auth: bool,
    busy: bool,
    syncing: bool,
    sync_due: Option<Instant>,
    sync_error: Option<&'static str>,
    epoch: u64,
    fields: Vec<Entity<InputState>>,
    search: Option<Entity<InputState>>,
    copied: Option<ClipboardCopy>,
    last_used: Option<Instant>,
}

impl VaultView {
    fn show_form(&self) -> bool {
        self.create || self.path.is_some() || self.editing
    }
}

const FIELDS: [&str; 5] = [
    "Title",
    "Username",
    "Password",
    "Setup link (otpauth://totp/…)",
    "Website or domain (optional)",
];

impl Dashboard {
    pub(super) fn tabs(&self, cx: &mut Context<Self>) -> Div {
        let mut bar = div()
            .h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(self.color(0xd3d8df))
            .child(img(self.logo.clone()).size(px(26.)))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .mr_3()
                    .child("pVault"),
            );
        for (id, label, tab) in [
            ("passwords", "Passwords", Screen::Passwords),
            ("authenticators", "Authenticators", Screen::Authenticators),
            ("messages", "Messages", Screen::Inbox),
        ] {
            let active = self.screen == tab
                || tab == Screen::Inbox && matches!(self.screen, Screen::Settings | Screen::Setup);
            bar = bar.child(
                Button::new(id)
                    .label(label)
                    .ghost()
                    .when(active, |b| {
                        b.bg(self.color(0xe8f0ff)).text_color(self.color(INK))
                    })
                    .on_click(cx.listener(move |s, _, window, cx| {
                        s.select_tab(tab, window, cx);
                    })),
            );
        }
        bar.child(div().flex_1())
            .when(self.vault.opened.is_some() || self.vault.busy, |bar| {
                bar.child(
                    Button::new("lock-vault")
                        .label("Lock pVault")
                        .icon(IconName::EyeOff)
                        .ghost()
                        .on_click(cx.listener(|s, _, w, cx| s.lock_app(w, cx))),
                )
            })
    }

    fn select_tab(&mut self, tab: Screen, window: &mut Window, cx: &mut Context<Self>) {
        if self.screen == tab {
            return;
        }
        if tab == Screen::Inbox {
            self.show(Screen::Inbox, cx);
            return;
        }
        if self.vault.search.is_none() {
            self.vault_inputs(window, cx);
        }
        if self
            .vault
            .opened
            .as_ref()
            .and_then(OpenVault::cloud)
            .is_some()
        {
            self.vault.folder = 0;
        }
        self.screen = tab;
        self.vault.selected = None;
        self.vault.last_used = Some(Instant::now());
        self.notice.clear();
        cx.notify();
    }
    fn vault_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search entries"));
        cx.subscribe(&search, |s, _, event: &input::InputEvent, cx| {
            if matches!(event, input::InputEvent::Change) {
                s.vault.selected = None;
                s.vault.last_used = Some(Instant::now());
                cx.notify();
            }
        })
        .detach();
        self.vault.search = Some(search);
        self.reset_fields(window, cx);
    }
    fn reset_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.vault.fields = FIELDS
            .iter()
            .enumerate()
            .map(|(i, label)| {
                let label = if self.vault.create && i == 3 {
                    "Confirm password"
                } else {
                    *label
                };
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(label)
                        .masked(matches!(i, 2 | 3))
                });
                cx.subscribe(&input, |s, _, _: &input::InputEvent, _| {
                    s.vault.last_used = Some(Instant::now())
                })
                .detach();
                input
            })
            .collect();
    }
    fn lock_vault(&mut self, cx: &mut Context<Self>) {
        if let Some(copy) = self.vault.copied.take() {
            copy.clear_if_unchanged(cx);
        }
        self.vault = VaultView {
            epoch: self.vault.epoch + 1,
            ..Default::default()
        };
        self.notice.clear();
        cx.notify();
    }
    pub(super) fn vault_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(copy) = self
            .vault
            .copied
            .take_if(|c| c.started.elapsed() >= c.timeout)
        {
            copy.clear_if_unchanged(cx);
        }
        if self
            .vault
            .last_used
            .is_some_and(|t| t.elapsed() >= Duration::from_secs(300))
        {
            self.lock_app(window, cx);
        } else if self.vault.opened.is_some() {
            self.poll_cloud(cx);
            self.poll_health(cx);
            self.poll_icons(cx);
            if matches!(self.screen, Screen::Passwords | Screen::Authenticators) {
                cx.notify();
            }
        }
    }
    fn choose_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open KDBX".into()),
        });
        let epoch = self.vault.epoch;
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |s, w, cx| {
                if epoch != s.vault.epoch {
                    return;
                }
                if s.has_open_vault() {
                    s.lock_app(w, cx);
                } else {
                    s.lock_vault(cx);
                }
                s.vault_inputs(w, cx);
                s.vault.path = Some(path);
                s.vault.last_used = Some(Instant::now());
                s.vault.fields[2].update(cx, |i, cx| i.focus(w, cx));
            });
        })
        .detach();
    }
    fn run_vault(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        operation: impl FnOnce() -> Result<OpenVault, &'static str> + Send + 'static,
    ) {
        self.vault.busy = true;
        self.notice.clear();
        self.vault.last_used = Some(Instant::now());
        let epoch = self.vault.epoch;
        if !self.vault.editing {
            self.reset_fields(window, cx);
        }
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { operation() })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                if s.vault.epoch != epoch {
                    return;
                }
                s.vault.busy = false;
                match result {
                    Ok(vault) => {
                        let edited = s.vault.edit_id;
                        s.enter_vault(vault, w, cx);
                        if let Some(id) = edited
                            && let Some(v) = &s.vault.opened
                        {
                            s.vault.selected = v.rows.iter().position(|r| r.id == id);
                        }
                    }
                    Err(message) => s.notice = message.into(),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn submit_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.vault.busy {
            return;
        }
        if let Some(id) = self.vault.edit_id {
            self.save_login(id, window, cx);
            return;
        }
        let field = |i: usize| self.vault.fields[i].read(cx).value().to_string();
        let password = Zeroizing::new(field(2));
        if !self.vault.editing && password.is_empty() {
            self.notice = "Enter your vault password.".into();
            cx.notify();
            return;
        }
        if let Some(path) = self.vault.path.clone() {
            let credentials = Credentials::password(password.to_string());
            self.run_vault(window, cx, move || OpenVault::load(path, credentials));
            return;
        }
        if let Some(vault) = &self.vault.opened {
            let link = Zeroizing::new(field(3));
            let mut entry =
                match make_entry(field(0), field(1), &password, &link, self.vault.adding_auth) {
                    Ok(entry) => entry,
                    Err(error) => {
                        self.notice = error.into();
                        cx.notify();
                        return;
                    }
                };
            entry.set_url(field(4).trim().to_owned());
            let mut file = vault.file.clone();
            if let Some(cloud) = vault.cloud().cloned() {
                let folder = vault.folders[self.vault.folder].id;
                let auth = self.vault.adding_auth;
                self.run_vault(window, cx, move || cloud.update(file, entry, folder, auth));
                return;
            };
            let Some(group) = file
                .database
                .root_mut()
                .group_by_uuid_mut(vault.folders[self.vault.folder].id)
            else {
                return;
            };
            group.entries_mut().push(entry);
            self.save_local(file, window, cx);
            return;
        }
        if *password != *Zeroizing::new(field(3)) {
            self.notice = "The passwords differ. Enter them again.".into();
            cx.notify();
            return;
        }
        self.save_copy(
            KdbxFile::new(Database::new("Personal".into())),
            Credentials::password(password.to_string()),
            window,
            cx,
        );
    }
    fn save_local(&mut self, file: KdbxFile, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Source::Local { local, credentials }) =
            self.vault.opened.as_ref().map(|v| &v.source)
        else {
            return;
        };
        let local = local.clone();
        let credentials = credentials.clone();
        self.run_vault(w, cx, move || {
            let (local, verified) = local.save(file, &credentials)?;
            OpenVault::from_file(verified, Source::Local { local, credentials })
        });
    }
    fn save_copy(
        &mut self,
        file: KdbxFile,
        credentials: Credentials,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picked = cx.prompt_for_new_path(&dirs_downloads(), Some("Vault.kdbx"));
        let epoch = self.vault.epoch;
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else {
                return;
            };
            let _ = this.update_in(cx, |s, w, cx| {
                if epoch != s.vault.epoch || s.vault.busy {
                    return;
                }
                s.run_vault(w, cx, move || {
                    pvault_store::save_new(file, &credentials, &path)?;
                    OpenVault::load(path, credentials)
                });
            });
        })
        .detach();
    }
}

struct ClipboardCopy {
    row: usize,
    field: CopyField,
    started: Instant,
    timeout: Duration,
    text: Zeroizing<String>,
}

impl ClipboardCopy {
    fn clear_if_unchanged(self, cx: &mut App) {
        if cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref()
            == Some(self.text.as_str())
        {
            cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum CopyField {
    Code,
    Password,
    Username,
}

impl Dashboard {
    fn copy_vault(&mut self, i: usize, field: CopyField, cx: &mut Context<Self>) {
        let Some(vault) = &self.vault.opened else {
            return;
        };
        let Some(row) = vault.rows.get(i) else {
            return;
        };
        let Some(entry) = vault.file.database.root().entry_by_uuid(row.id) else {
            return;
        };
        let time = now();
        let (text, timeout) = match field {
            CopyField::Code => {
                let Some(account) = &row.account else {
                    return;
                };

                (account.code(time), account.remaining(time).min(30))
            }
            CopyField::Password => (entry.password().expose_secret().to_string(), 30),
            CopyField::Username => (row.user.clone(), 30),
        };
        if text.is_empty() {
            return;
        }
        let text = Zeroizing::new(text);
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        let started = Instant::now();
        self.vault.copied = Some(ClipboardCopy {
            row: i,
            field,
            started,
            timeout: Duration::from_secs(timeout),
            text,
        });
        self.vault.last_used = Some(started);
        cx.notify();
    }
    fn copied(&self, row: usize, field: CopyField) -> bool {
        self.vault.copied.as_ref().is_some_and(|c| {
            c.row == row && c.field == field && c.started.elapsed() < Duration::from_secs(2)
        })
    }
    fn field_label(&self, i: usize) -> &'static str {
        match i {
            2 if self.vault.edit_id.is_some() => "New password (leave blank to keep current)",
            3 if self.vault.create => "Confirm password",
            3 => "Authenticator setup link",
            0 if self.vault.adding_auth => "Title (optional)",
            1 if self.vault.adding_auth => "Username (optional)",
            _ => FIELDS[i],
        }
    }
    fn form_spec(&self) -> (&'static str, &'static str, &'static [usize]) {
        if self.vault.edit_id.is_some() {
            return (
                "Edit login",
                if self.in_cloud() {
                    "Save and sync"
                } else {
                    "Save"
                },
                &[0, 4, 1, 2],
            );
        }
        match (
            self.vault.editing,
            self.vault.adding_auth,
            self.vault.create,
        ) {
            (true, true, _) if self.in_cloud() => ("Add authenticator", "Save and sync", &[3]),
            (true, false, _) if self.in_cloud() => {
                ("Add password", "Save and sync", &[0, 4, 1, 2, 3])
            }
            (true, true, _) => ("Add authenticator", "Save", &[0, 1, 3]),
            (true, false, _) => ("Add entry", "Save", &[0, 4, 1, 2, 3]),
            (_, _, true) => ("Create your pVault", "Create vault…", &[2, 3]),
            _ => ("Unlock pVault", "Unlock", &[2]),
        }
    }
    fn form_height(&self) -> f32 {
        match self.form_spec().2.len() {
            5 => 555.,
            4 => 490.,
            3 => 440.,
            _ => 270.,
        }
    }
    fn entry_form(&self, cx: &mut Context<Self>) -> Div {
        let (title, action, indices) = self.form_spec();
        let mut form = div()
            .v_flex()
            .w_full()
            .max_w(px(436.))
            .p_5()
            .gap_3()
            .child(self.heading(title));
        if let Some(path) = &self.vault.path {
            form = form.child(self.caption(filename(path)));
        }
        for &i in indices {
            let label = self.field_label(i);
            form = form.child(
                div()
                    .v_flex()
                    .gap_1()
                    .child(self.caption(label))
                    .child(Input::new(&self.vault.fields[i])),
            );
        }
        if self.vault.editing && self.in_cloud() {
            form = form.child(self.caption(
                "Changes are encrypted on this device and synced to your Papamo account.",
            ));
        }
        form.child(
            div()
                .h_flex()
                .gap_2()
                .child(
                    Button::new("save-vault")
                        .primary()
                        .label(action)
                        .on_click(cx.listener(|s, _, w, cx| s.submit_vault(w, cx))),
                )
                .child(
                    Button::new("cancel-vault")
                        .label(if self.vault.path.is_some() {
                            "Choose another vault"
                        } else {
                            "Cancel"
                        })
                        .on_click(cx.listener(|s, _, w, cx| {
                            s.reset_fields(w, cx);
                            s.vault.editing = false;
                            s.vault.edit_id = None;
                            s.vault.path = None;
                            s.vault.create = false;
                            s.notice.clear();
                            cx.notify();
                        })),
                ),
        )
    }
    pub(super) fn vault_view(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let centered = div()
            .v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3();
        if self.login_pending() {
            return centered
                .child(self.heading("Sign in to Papamo"))
                .child(self.papamo_choice(cx));
        }
        if self.vault.busy {
            return centered.child(if self.vault.editing && !self.in_cloud() {
                "Saving encrypted vault…"
            } else if self.signed_in() {
                "Syncing with Papamo…"
            } else {
                "Opening encrypted vault…"
            });
        }
        if self.awaiting_cloud_kit() {
            return self.cloud_unlock_view(cx);
        }
        if self.unlock_box && self.vault.opened.is_some() {
            return self.archive_step(cx);
        }
        if self.vault.show_form() {
            return div().size_full().child(
                div()
                    .id("vault-form")
                    .size_full()
                    .overflow_y_scroll()
                    .child(
                        centered
                            .min_h(px(self.form_height()))
                            .child(self.entry_form(cx))
                            .when(self.vault.path.is_some(), |d| {
                                d.child(self.papamo_choice(cx))
                            }),
                    ),
            );
        }
        let Some(vault) = &self.vault.opened else {
            return self.welcome(centered, cx);
        };
        let content = self.password_workspace(vault, window, cx);
        div()
            .v_flex()
            .size_full()
            .child(self.icon_permission(vault, cx))
            .child(div().flex_1().min_h_0().child(content))
    }
    fn password_workspace(
        &self,
        vault: &OpenVault,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if self.show_health() {
            return self.health_view(vault, window, cx);
        }
        self.open_view(vault, window, cx)
    }
    fn welcome(&self, centered: Div, cx: &mut Context<Self>) -> Div {
        centered
            .child(img(self.logo.clone()).size(px(54.)))
            .child(self.heading("Welcome to pVault"))
            .child(self.caption(
                "Sync passwords, authenticators and messages with your pSMS recovery kit.",
            ))
            .child(self.papamo_choice(cx))
            .child(self.caption("Or use a local vault"))
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap_3()
                    .mt_2()
                    .child(
                        button("files", "Open existing vault…")
                            .on_click(cx.listener(|s, _, w, cx| s.choose_vault(w, cx))),
                    )
                    .child(
                        button("add-destination", "Create vault").on_click(cx.listener(
                            |s, _, w, cx| {
                                s.vault.create = true;
                                s.vault_inputs(w, cx);
                                s.vault.fields[2].update(cx, |i, cx| i.focus(w, cx));
                                s.touch_vault();
                                cx.notify();
                            },
                        )),
                    ),
            )
    }
    fn open_view(&self, vault: &OpenVault, window: &Window, cx: &mut Context<Self>) -> Div {
        let auth = self.screen == Screen::Authenticators;
        let wide = window.viewport_size().width >= px(790.);
        let query = self
            .vault
            .search
            .as_ref()
            .map(|search| search.read(cx).value().trim().to_lowercase())
            .unwrap_or_default();
        let visible: Vec<_> = vault.folders[self.vault.folder]
            .range
            .clone()
            .filter(|&i| vault.visible(i, auth) && vault.rows[i].matches(auth, &query))
            .collect();
        let current = self
            .vault
            .selected
            .filter(|i| visible.contains(i))
            .or_else(|| visible.first().copied());
        let left = self.groups(vault, auth, wide, cx);
        let toolbar = self.toolbar(auth, cx);
        let header = self.vault_header(auth, wide);
        let time = now();
        let mut list = div()
            .id("vault-list")
            .v_flex()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        if visible.is_empty() {
            list = list.child(div().p_5().child(self.caption(if !query.is_empty() {
                "No matching entries."
            } else if auth {
                "No authenticators in this group. Add a setup link to get started."
            } else {
                "No entries in this group."
            })));
        }
        for &i in &visible {
            list =
                list.child(self.entry_row(i, &vault.rows[i], current == Some(i), wide, time, cx));
        }
        let mut right = div()
            .v_flex()
            .h_full()
            .flex_1()
            .min_w_0()
            .child(toolbar)
            .child(header)
            .child(list);
        if let Some(i) = current {
            right = right.child(self.details(vault, i, cx));
        }
        if auth && vault.skipped > 0 {
            right =
                right.child(div().px_4().py_2().child(
                    self.caption(format!("{} unsupported OTP entries hidden.", vault.skipped)),
                ));
        }
        div().h_flex().size_full().child(left).child(right)
    }

    fn groups(&self, vault: &OpenVault, auth: bool, wide: bool, cx: &mut Context<Self>) -> Div {
        let mut tree = div()
            .id("groups")
            .v_flex()
            .flex_1()
            .overflow_y_scroll()
            .gap_1()
            .px_2();
        for (i, folder) in vault.folders.iter().enumerate() {
            if !auth && vault.cloud().is_some_and(|c| c.group == folder.id) {
                continue;
            }
            let count = folder
                .range
                .clone()
                .filter(|&j| vault.visible(j, auth))
                .count();
            tree = tree.child(
                div()
                    .id(("group", i))
                    .h_flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_2()
                    .flex_shrink_0()
                    .rounded_md()
                    .cursor_pointer()
                    .when(i == self.vault.folder, |d| d.bg(self.color(0xdce2ea)))
                    .hover(|d| d.bg(self.color(0xe9eaee)))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.vault.folder = i;
                        s.vault.selected = None;
                        s.vault.last_used = Some(Instant::now());
                        cx.notify();
                    }))
                    .child(
                        div()
                            .ml(px(folder.depth.saturating_sub(1).min(5) as f32 * 12.))
                            .child(Icon::new(IconName::FolderOpen).small()),
                    )
                    .child(div().flex_1().truncate().text_sm().child(if i == 0 {
                        "All entries".to_string()
                    } else {
                        folder.name.clone()
                    }))
                    .child(self.caption(count.to_string())),
            );
        }
        div()
            .v_flex()
            .h_full()
            .w(px(if wide { 212. } else { 158. }))
            .flex_shrink_0()
            .gap_2()
            .bg(self.color(0xf1f3f6))
            .border_r_1()
            .border_color(self.color(0xd3d8df))
            .child(
                div()
                    .px_4()
                    .pt_4()
                    .pb_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(match &vault.source {
                        Source::Local { local, .. } => filename(local.path()),
                        Source::Papamo(_) => self
                            .papamo_account()
                            .map(|a| a.username.clone())
                            .unwrap_or_default(),
                    }),
            )
            .child(tree)
            .child(self.sync_controls(cx))
    }
    fn toolbar(&self, auth: bool, cx: &mut Context<Self>) -> Div {
        div()
            .h_flex()
            .items_center()
            .flex_wrap()
            .gap_3()
            .p_3()
            .when(!auth, |d| d.child(self.health_button(cx)))
            .child(
                button(
                    "add-destination",
                    if auth {
                        "Add authenticator"
                    } else {
                        "Add entry"
                    },
                )
                .primary()
                .on_click(cx.listener(|s, _, w, cx| {
                    s.reset_fields(w, cx);
                    s.vault.editing = true;
                    s.vault.adding_auth = s.screen == Screen::Authenticators;
                    s.vault.last_used = Some(Instant::now());
                    cx.notify();
                })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(145.))
                    .child(Input::new(self.vault.search.as_ref().unwrap())),
            )
    }
    fn vault_header(&self, auth: bool, wide: bool) -> Div {
        div()
            .h_flex()
            .gap_3()
            .px_4()
            .py_2()
            .text_xs()
            .text_color(self.color(MUTED))
            .bg(self.color(0xf9fafb))
            .border_y_1()
            .border_color(self.color(0xdce0e5))
            .child(cell("Title"))
            .when(wide || !auth, |d| d.child(cell("Username")))
            .when(auth, |d| {
                d.child(div().w(px(115.)).child("Code"))
                    .child(div().w(px(66.)).child("Expires"))
                    .child(div().w(px(26.)))
            })
            .when(!auth && wide, |d| d.child(cell("URL")))
    }

    fn entry_row(
        &self,
        i: usize,
        row: &Row,
        active: bool,
        wide: bool,
        time: u64,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let auth = self.screen == Screen::Authenticators;
        let mut line = div()
            .id(("vault-row", i))
            .h_flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_2()
            .flex_shrink_0()
            .cursor_pointer()
            .text_sm()
            .border_b_1()
            .border_color(self.color(0xe9eaee))
            .hover(|d| d.bg(self.color(0xf1f3f6)))
            .when(active, |d| d.bg(self.color(0xe8f0ff)))
            .on_click(cx.listener(move |s, event: &ClickEvent, w, cx| {
                if !auth && event.click_count() == 2 {
                    s.edit_login(i, w, cx);
                    return;
                }
                s.vault.selected = Some(i);
                s.vault.last_used = Some(Instant::now());
                cx.notify();
            }))
            .child(
                div()
                    .h_flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(self.site_icon(row, 22.))
                    .child(cell(&row.title).font_weight(FontWeight::MEDIUM)),
            );
        if wide || !auth {
            line = line.child(cell(&row.user));
        }
        if auth && let Some(account) = &row.account {
            line = line
                .child(
                    div()
                        .w(px(115.))
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(otp::spaced(&account.code(time))),
                )
                .child(self.countdown(account, time))
                .child(
                    Button::new(("copy-code", i))
                        .ghost()
                        .small()
                        .icon(if self.copied(i, CopyField::Code) {
                            IconName::Check
                        } else {
                            IconName::Copy
                        })
                        .tooltip("Copy code")
                        .on_click(
                            cx.listener(move |s, _, _, cx| s.copy_vault(i, CopyField::Code, cx)),
                        ),
                );
        } else if wide {
            line = line.child(cell(&row.url));
        }

        line
    }
    fn countdown(&self, account: &Account, time: u64) -> Div {
        let left = account.remaining(time);
        let color = if left <= 5 {
            if self.dark { 0xffbe72 } else { 0xa84909 }
        } else if self.dark {
            0x86b5ff
        } else {
            BLUE
        };
        div()
            .v_flex()
            .gap_1()
            .w(px(66.))
            .child(div().text_xs().child(format!("{left}s")))
            .child(
                div()
                    .h(px(4.))
                    .rounded_full()
                    .bg(self.color(0xdce2ea))
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(rgb(color))
                            .w(relative(left as f32 / account.period as f32)),
                    ),
            )
    }
    fn details(&self, vault: &OpenVault, i: usize, cx: &mut Context<Self>) -> Div {
        let row = &vault.rows[i];
        let entry = vault.file.database.root().entry_by_uuid(row.id).unwrap();
        let group = vault.file.database.root().group_by_uuid(row.group).unwrap();
        let mut detail = div()
            .v_flex()
            .gap_2()
            .p_4()
            .border_t_1()
            .border_color(self.color(0xd3d8df))
            .bg(self.color(0xf9fafb))
            .child(
                div()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{}  /  {}", group.name(), row.title)),
            );
        if self.screen == Screen::Authenticators
            && let Some(account) = &row.account
        {
            detail = detail.child(self.caption(format!(
                "{}  ·  {}  ·  Every {} seconds",
                account.label, account.algorithm, account.period
            )));
        } else {
            detail = detail
                .child(self.caption(format!("Username   {}", row.user)).truncate())
                .child(self.caption(format!("URL   {}", entry.url())).truncate())
                .when(!entry.notes().is_empty(), |d| {
                    d.child(
                        self.caption(format!("Notes   {}", entry.notes()))
                            .truncate(),
                    )
                });
        }
        let mut actions = div().h_flex().gap_2().flex_wrap();
        if self.screen == Screen::Passwords {
            actions = actions.child(
                button("edit-login", "Edit login")
                    .on_click(cx.listener(move |s, _, w, cx| s.edit_login(i, w, cx))),
            );
            for (id, label, field, empty) in [
                (
                    "copy-user",
                    "Copy username",
                    CopyField::Username,
                    row.user.is_empty(),
                ),
                (
                    "copy-pass",
                    "Copy password",
                    CopyField::Password,
                    entry.password().expose_secret().is_empty(),
                ),
            ] {
                actions = actions.child(
                    Button::new(id)
                        .label(if self.copied(i, field) {
                            "Copied"
                        } else {
                            label
                        })
                        .disabled(empty)
                        .on_click(cx.listener(move |s, _, _, cx| s.copy_vault(i, field, cx))),
                );
            }
        }
        if let Some(account) = &row.account {
            let time = now();
            actions = actions
                .child(
                    Button::new("detail-code")
                        .icon(IconName::Copy)
                        .label(if self.copied(i, CopyField::Code) {
                            "Copied".to_string()
                        } else {
                            format!("Copy {}", otp::spaced(&account.code(time)))
                        })
                        .on_click(
                            cx.listener(move |s, _, _, cx| s.copy_vault(i, CopyField::Code, cx)),
                        ),
                )
                .child(self.countdown(account, time));
        }
        detail.child(actions)
    }
}
fn filename(path: &std::path::Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn cell(value: &str) -> Div {
    div().flex_1().min_w_0().truncate().child(value.to_owned())
}

#[cfg(test)]
mod tests;
