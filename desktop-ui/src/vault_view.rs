mod cloud;
mod generate;
mod local_keys;
use local_keys::{local_credentials, pick_file};
mod search;
mod tools;
mod workspace;
use pvault_store::manage::{Change, Item};
use tools::Panel;
use workspace::{Preview, Sort};
mod edit;
mod editor;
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
    notes: String,
    modified: String,
    attached: bool,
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
    fn resolved_password(&self, entry: &Entry) -> String {
        use keepassxcr::model::placeholders::{Context, resolve};
        let value = entry.password().expose_secret();
        if !value.contains('{') {
            return value.to_owned();
        }
        let database = match &self.source {
            Source::Local { local, .. } => local.path(),
            Source::Papamo(_) => std::path::Path::new(""),
        };
        resolve(
            entry,
            value,
            Context {
                root: self.file.database.root(),
                database,
            },
        )
    }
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
    /// Leaves entries with this address out of every list, and keeps them in the file.
    fn hide(&mut self, url: &str) {
        let shown: Vec<bool> = self.rows.iter().map(|r| r.url != url).collect();
        let before = |end: usize| shown[..end].iter().filter(|keep| **keep).count();
        for folder in &mut self.folders {
            folder.range = before(folder.range.start)..before(folder.range.end);
        }
        self.rows.retain(|r| r.url != url);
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
        let root = result.file.database.root();
        if !std::iter::once(root.uuid())
            .chain(root.descendant_uuids())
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
            notes: if entry.protected_fields().contains("Notes") {
                String::new()
            } else {
                entry
                    .notes()
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(160)
                    .collect()
            },
            modified: entry.times().last_modification.to_iso(),
            attached: !entry.attachments().is_empty(),
        });
    }
    for child in group.groups() {
        index(child, bin, depth + 1, rows, folders, skipped);
    }
    folders[slot].range.end = rows.len();
}

#[derive(Default)]
pub(super) struct VaultView {
    panel: Option<Panel>,
    preview: Preview,
    order: Sort,
    descending: bool,
    parked: Vec<OpenVault>,
    health_open: bool,
    opened: Option<OpenVault>,
    selected: Option<usize>,
    folder: usize,
    path: Option<PathBuf>,
    key_file: Option<keepassxcr::crypto::KeyFile>,
    create: bool,
    editing: bool,
    draft: Option<Entry>,
    generator: Option<generate::Generator>,
    page: editor::Page,
    edit_id: Option<Uuid>,
    pending_selection: Option<Uuid>,
    adding_auth: bool,
    busy: bool,
    syncing: bool,
    sync_due: Option<Instant>,
    sync_error: Option<&'static str>,
    epoch: u64,
    notes: Option<Entity<input::TextareaState>>,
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

const FIELDS: [&str; 12] = [
    "Title",
    "Username",
    "Password",
    "Setup link (otpauth://totp/…)",
    "Website or domain (optional)",
    "Notes",
    "Tags (separate with semicolons)",
    "Expires (YYYY-MM-DD or UTC timestamp)",
    "Length",
    "Current password",
    "Field name",
    "Protected value",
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
        self.vault.generator = None;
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
        if self.vault.panel.take().is_some() {
            self.reset_fields(window, cx);
        }
        self.screen = tab;
        self.vault.selected = None;
        self.vault.last_used = Some(Instant::now());
        self.notice.clear();
        cx.notify();
    }
    fn vault_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search entries…"));
        cx.subscribe(&search, |s, _, event: &input::InputEvent, cx| {
            if matches!(event, input::InputEvent::Change) {
                s.vault.panel = None;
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
        self.vault.generator = None;
        let notes = cx.new(|cx| input::TextareaState::new(window, cx).auto_grow(2, 4));
        cx.subscribe(&notes, |s, _, _: &input::InputEvent, _| s.touch_vault())
            .detach();
        self.vault.notes = Some(notes);
        self.vault.fields = FIELDS
            .iter()
            .enumerate()
            .map(|(i, label)| {
                let label = match (self.vault.panel, i) {
                    (_, 2) if self.vault.edit_id.is_some() => {
                        "Leave blank to keep current password"
                    }
                    (Some(Panel::Group), 0) => "Group name",
                    (Some(Panel::Password), 2) => "New password",
                    (Some(Panel::Password), 3) => "Confirm new password",
                    (_, 3) if self.vault.create => "Confirm password",
                    _ => *label,
                };
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(label)
                        .masked(matches!(i, 2 | 3 | 9 | 11))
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
        let picked = pick_file("Open KDBX", cx);
        let epoch = self.vault.epoch;
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = picked.await else { return };
            let _ = this.update_in(cx, |s, w, cx| {
                if epoch != s.vault.epoch {
                    return;
                }
                if s.vault.busy {
                    return;
                }
                if s.in_cloud() {
                    s.lock_app(w, cx);
                } else if !s.has_open_vault() {
                    s.lock_vault(cx);
                }
                s.vault.panel = None;
                s.vault_inputs(w, cx);
                s.vault.key_file = None;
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
                s.finish_operation(result, w, cx);
                cx.notify();
            });
        })
        .detach();
    }
    fn finish_operation(
        &mut self,
        result: Result<OpenVault, &'static str>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let vault = match result {
            Ok(v) => v,
            Err(message) => {
                self.vault.pending_selection = None;
                self.notice = message.into();
                return;
            }
        };
        let edited = self.vault.pending_selection.take().or(self.vault.edit_id);
        if self.vault.path.is_some() && self.has_open_vault() {
            if self.already_open(&vault) {
                self.notice = "This vault is already open.".into();
                return;
            }
            self.switch_vault(vault, w, cx);
        } else {
            self.enter_vault(vault, w, cx);
        }
        if let (Some(id), Some(v)) = (edited, &self.vault.opened) {
            self.vault.selected = v.rows.iter().position(|r| r.id == id);
            self.vault.folder = v.folders.iter().position(|f| f.id == id).unwrap_or(0);
        }
    }
    fn already_open(&self, v: &OpenVault) -> bool {
        let Source::Local { local, .. } = &v.source else {
            return false;
        };
        self.vault
            .opened
            .iter()
            .chain(self.vault.parked.iter())
            .any(
                |v| matches!(&v.source,Source::Local{local:other,..} if other.path()==local.path()),
            )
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
        if !self.vault.editing && password.is_empty() && self.vault.key_file.is_none() {
            self.notice = "Enter your vault password.".into();
            cx.notify();
            return;
        }
        if let Some(path) = self.vault.path.clone() {
            let credentials = local_credentials(&password, self.vault.key_file.clone());
            self.run_vault(window, cx, move || OpenVault::load(path, credentials));
            return;
        }
        if self.vault.opened.is_some() {
            self.add_record(window, cx);
            return;
        }
        if *password != *Zeroizing::new(field(3)) {
            self.notice = "The passwords differ. Enter them again.".into();
            cx.notify();
            return;
        }
        self.save_copy(
            KdbxFile::new(Database::new("Personal".into())),
            local_credentials(&password, self.vault.key_file.clone()),
            window,
            cx,
        );
    }
    fn add_record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = |i: usize| self.vault.fields[i].read(cx).value().to_string();
        let password = Zeroizing::new(field(2));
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
            if let Some(draft) = &self.vault.draft {
                self.apply_draft(&mut entry, draft);
                entry.set_uuid(draft.uuid());
            }
            entry.set_url(field(4).trim().to_owned());
            if let Err(msg) = self.metadata(&mut entry, cx) {
                self.notice = msg.into();
                cx.notify();
                return;
            }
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
        }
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
            CopyField::Password => (vault.resolved_password(entry), 30),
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
                "Edit Entry",
                if self.in_cloud() {
                    "Save and sync"
                } else {
                    "Save"
                },
                &[0, 4, 1, 2, 5, 6, 7],
            );
        }
        match (
            self.vault.editing,
            self.vault.adding_auth,
            self.vault.create,
        ) {
            (true, true, _) if self.in_cloud() => ("Add authenticator", "Save and sync", &[3]),
            (true, false, _) if self.in_cloud() => {
                ("New Entry", "Save and sync", &[0, 4, 1, 2, 3, 5, 6, 7])
            }
            (true, true, _) => ("Add authenticator", "Save", &[0, 1, 3]),
            (true, false, _) => ("New Entry", "Save", &[0, 4, 1, 2, 3, 5, 6, 7]),
            (_, _, true) => ("Create your pVault", "Create vault…", &[2, 3]),
            _ => ("Unlock pVault Database", "Unlock", &[2]),
        }
    }
    fn form_height(&self) -> f32 {
        match self.form_spec().2.len() {
            3 => 440.,
            _ => 410.,
        }
    }
    fn entry_form(&self, cx: &mut Context<Self>) -> Div {
        let (title, action, indices) = self.form_spec();
        let mut form = div()
            .v_flex()
            .w_full()
            .max_w(px(680.))
            .p_5()
            .gap_3()
            .child(self.heading(title));
        if let Some(path) = &self.vault.path {
            form = form.child(self.caption(path.display().to_string()).truncate());
        }
        for &i in indices {
            if i == 5 {
                form = form.child(
                    div()
                        .v_flex()
                        .gap_1()
                        .child(self.caption("Notes"))
                        .child(input::Textarea::new(self.vault.notes.as_ref().unwrap())),
                );
                continue;
            }
            let label = self.field_label(i);
            form = form.child(div().v_flex().gap_1().child(self.caption(label)).child(
                if i == 2 && self.vault.create {
                    self.password_input(cx)
                } else {
                    Input::new(&self.vault.fields[i]).when(i == 2, |input| input.mask_toggle())
                },
            ));
        }
        if !self.vault.editing {
            form = form.child(self.key_file_control(cx));
        }

        if self.vault.editing && self.in_cloud() {
            form = form.child(self.caption(
                "Changes are encrypted on this device and synced to your Papamo account.",
            ));
        }
        form.child(self.form_actions(action, cx))
    }
    pub(super) fn vault_view(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let body = self.vault_surface(window, cx);
        if let Some(g) = &self.vault.generator {
            return div()
                .relative()
                .size_full()
                .child(body)
                .child(self.generator_popup(g, cx));
        }
        body
    }
    fn vault_surface(&self, window: &Window, cx: &mut Context<Self>) -> Div {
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
            return centered.child(self.busy_label());
        }
        if self.awaiting_cloud_kit() {
            return self.cloud_unlock_view(cx);
        }
        if self.unlock_box && self.vault.opened.is_some() {
            return self.archive_step(cx);
        }
        if let (Some(panel), Some(v)) = (
            self.vault.panel.filter(|p| !matches!(p, Panel::Entry(_))),
            &self.vault.opened,
        ) {
            return self.tools_view(v, panel, cx);
        }
        if self.vault.editing && !self.vault.adding_auth {
            return self.login_editor(cx);
        }
        if self.vault.show_form() {
            return self.form_scroll(centered, cx);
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
    fn busy_label(&self) -> &'static str {
        if self.vault.editing && !self.in_cloud() {
            "Saving encrypted vault…"
        } else if self.signed_in() {
            "Syncing with Papamo…"
        } else {
            "Opening encrypted vault…"
        }
    }
    fn form_scroll(&self, centered: Div, cx: &mut Context<Self>) -> Div {
        div().size_full().child(
            div()
                .id("vault-form")
                .size_full()
                .overflow_y_scroll()
                .child(
                    centered
                        .min_h(px(self.form_height()))
                        .child(self.entry_form(cx))
                        .when(
                            self.vault.path.is_some() && self.vault.opened.is_none(),
                            |d| d.child(self.papamo_choice(cx)),
                        ),
                ),
        )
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
            .child(img(self.logo.clone()).size(px(82.)))
            .child(self.heading("Welcome to pVault"))
            .child(
                div()
                    .h_flex()
                    .flex_wrap()
                    .gap_3()
                    .mt_2()
                    .justify_center()
                    .child(self.papamo_choice(cx))
                    .child(
                        button("files", "Open Database…")
                            .on_click(cx.listener(|s, _, w, cx| s.choose_vault(w, cx))),
                    )
                    .child(
                        button("add-destination", "Create Database").on_click(cx.listener(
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
        let parsed = search::Query::parse(&query);
        let mut visible: Vec<_> = vault.folders[self.vault.folder]
            .range
            .clone()
            .filter(|&i| vault.visible(i, auth) && parsed.matches(vault, i))
            .collect();
        self.order(vault, &mut visible);
        let current = self
            .vault
            .selected
            .filter(|i| visible.contains(i))
            .or_else(|| visible.first().copied());
        let left = self.groups(vault, auth, wide, cx);
        let toolbar = self.toolbar(vault, current, auth, cx);
        let extended = !auth && window.viewport_size().width >= px(1080.);
        let header = self.vault_header(auth, wide, extended, cx);
        let time = now();
        let mut list = div()
            .id("vault-list")
            .v_flex()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        if visible.is_empty() {
            list = list.child(div().p_5().child(self.caption(empty_message(auth, &query))));
        }
        for &i in &visible {
            list = list.child(self.entry_row(
                i,
                &vault.rows[i],
                current == Some(i),
                (wide, extended),
                time,
                cx,
            ));
        }
        let mut right = div()
            .v_flex()
            .h_full()
            .flex_1()
            .min_w_0()
            .child(header)
            .child(list);
        if let Some(i) = current {
            right = right.child(if auth {
                self.details(vault, i, cx)
            } else {
                self.inspector(
                    vault,
                    i,
                    (f32::from(window.viewport_size().height) * 0.36).clamp(175., 310.),
                    cx,
                )
            });
        }
        if auth && vault.skipped > 0 {
            right =
                right.child(div().px_4().py_2().child(
                    self.caption(format!("{} unsupported OTP entries hidden.", vault.skipped)),
                ));
        }
        div()
            .v_flex()
            .size_full()
            .child(toolbar)
            .child(div().h_flex().flex_1().min_h_0().child(left).child(right))
            .child(
                div()
                    .h_flex()
                    .justify_end()
                    .px_3()
                    .py_1()
                    .border_t_1()
                    .border_color(self.color(0xd3d8df))
                    .child(self.caption(format!("{} entries", visible.len()))),
            )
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
                    .on_click(cx.listener(move |s, _, w, cx| {
                        s.set_panel(None, w, cx);
                        s.vault.folder = i;
                        s.vault.selected = None;
                        s.vault.last_used = Some(Instant::now());
                        cx.notify();
                    }))
                    .child(
                        div()
                            .ml(px(folder.depth.min(5) as f32 * 12.))
                            .child(Icon::new(IconName::FolderOpen).small()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_sm()
                            .child(folder.name.clone()),
                    )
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
            .when(!auth, |d| {
                d.child(
                    div()
                        .id("recycle-bin")
                        .h_flex()
                        .gap_2()
                        .items_center()
                        .mx_2()
                        .p_2()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|d| d.bg(self.color(0xdce2ea)))
                        .child(workspace::catalog(gpui_kit::assets::IconName::Trash).small())
                        .child(div().text_sm().child("Recycle Bin"))
                        .on_click(cx.listener(|s, _, w, cx| s.set_panel(Some(Panel::Bin), w, cx))),
                )
                .child(self.shortcuts(cx))
            })
            .when(self.in_cloud(), |d| d.child(self.sync_controls(cx)))
    }
    fn vault_header(&self, auth: bool, wide: bool, extended: bool, cx: &mut Context<Self>) -> Div {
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
            .child(self.sort_column("Title", Sort::Title, cx))
            .when(wide || !auth, |d| {
                d.child(self.sort_column("Username", Sort::Username, cx))
            })
            .when(auth, |d| {
                d.child(div().w(px(115.)).child("Code"))
                    .child(div().w(px(66.)).child("Expires"))
                    .child(div().w(px(26.)))
            })
            .when(!auth && wide, |d| {
                d.child(self.sort_column("URL", Sort::Url, cx))
            })
            .when(extended, |d| {
                d.child(self.sort_column("Notes", Sort::Notes, cx))
                    .child(self.sort_column("Modified", Sort::Modified, cx))
            })
    }

    fn entry_row(
        &self,
        i: usize,
        row: &Row,
        active: bool,
        (wide, extended): (bool, bool),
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
            .py_1()
            .flex_shrink_0()
            .cursor_pointer()
            .text_sm()
            .border_b_1()
            .border_color(self.color(0xe9eaee))
            .hover(|d| d.bg(self.color(0xf1f3f6)))
            .when(active, |d| {
                d.bg(if self.dark {
                    rgb(0x284b70)
                } else {
                    rgb(0xcde5ff)
                })
            })
            .on_click(cx.listener(move |s, event: &ClickEvent, w, cx| {
                if !auth && event.click_count() == 2 {
                    s.edit_login(i, w, cx);
                    return;
                }
                s.set_panel(None, w, cx);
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
                    .when(row.attached, |d| {
                        d.child(workspace::catalog(gpui_kit::assets::IconName::Paperclip).small())
                    })
                    .child(self.site_icon(row, 20.))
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
            line = line.child(cell(&row.url)).when(extended, |d| {
                d.child(cell(&row.notes))
                    .child(cell(row.modified.get(..10).unwrap_or_default()))
            });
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
fn empty_message(auth: bool, query: &str) -> &'static str {
    match (auth, query.is_empty()) {
        (_, false) => "No matching entries.",
        (true, true) => "No authenticators in this group. Add a setup link to get started.",
        _ => "No entries in this group.",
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
