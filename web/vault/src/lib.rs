//! Browser adapter over the desktop KDBX codec. The worker owns this object.
//! Edits are made on a copy and published only after a successful revision check.
use keepassxcr::{
    Credentials, Database, Entry, Group, KdbxFile,
    crypto::KeyFile,
    format::{read_kdbx_bytes, write_kdbx_bytes},
    model::{Attachment, Timestamp},
    secrecy::ExposeSecret,
};
use pvault_operations as manage;
use pvault_operations::{ARCHIVE_FIELD, Change, Item};
use serde_json::{Value, json};
use uuid::Uuid;
use wasm_bindgen::prelude::*;

const INVALID: &str = "Invalid vault change.";
const MISSING: &str = "This entry is unavailable.";
type Result<T> = std::result::Result<T, &'static str>;

fn credentials(password: String, file: &[u8]) -> Result<Credentials> {
    if file.len() > 16 * 1024 * 1024 {
        return Err("Key files can be at most 16 MiB.");
    }
    let mut key = Credentials::builder();
    if !password.is_empty() {
        key = key.password(password);
    }
    if !file.is_empty() {
        key = key.key_file(KeyFile::from_bytes(file).map_err(|_| "Invalid key file.")?);
    }
    let creds = key.build();
    if creds.is_empty() {
        return Err("Enter a password or select a key file.");
    }
    Ok(creds)
}
fn id(s: &str) -> Result<Uuid> {
    Uuid::parse_str(s).map_err(|_| INVALID)
}
fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v[key].as_str().ok_or(INVALID)
}
fn index(v: &Value) -> Result<usize> {
    v["index"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or(INVALID)
}
fn visible(e: &&Entry) -> bool {
    !e.custom_fields().contains_key(ARCHIVE_FIELD)
}
fn summarize(
    group: &Group,
    bin: Option<Uuid>,
    in_bin: bool,
    depth: usize,
    groups: &mut Vec<Value>,
    entries: &mut Vec<Value>,
) {
    let trash = in_bin || Some(group.uuid()) == bin;
    groups.push(json!({"id":group.uuid(),"name":group.name(),"depth":depth,"trash":trash,"bin":Some(group.uuid())==bin}));
    for e in group.entries().iter().filter(visible) {
        let times = e.times();
        entries.push(json!({"id":e.uuid(),"title":e.title(),"user":e.username(),"url":e.url(),"notes":e.notes(),"tags":e.tags(),
            "folder":group.uuid(),"trash":trash,"modified":times.last_modification.to_iso(),
            "expiry":times.expires.then(||times.expiry.to_iso()),"otp":e.custom_fields().contains_key("otp"),
            "attachments":e.attachments().iter().map(|a|json!({"name":a.name(),"size":a.data().len()})).collect::<Vec<_>>(),
            "fields":e.custom_fields().keys().filter(|k|k.as_str()!="otp").collect::<Vec<_>>(),
            "history":e.history().iter().map(|h|json!({"title":h.title(),"user":h.username(),"url":h.url(),"files":h.attachments().len(),"fields":h.custom_fields().len(),"date":h.times().last_modification.to_iso()})).collect::<Vec<_>>()}));
    }
    for child in group.groups() {
        summarize(child, bin, trash, depth + 1, groups, entries);
    }
}

#[wasm_bindgen]
pub struct Vault(KdbxFile);
#[wasm_bindgen]
impl Vault {
    pub fn check_environment() -> Result<()> {
        getrandom::getrandom(&mut [0; 1]).map_err(|_| "Secure randomness unavailable.")?;
        if time::OffsetDateTime::now_utc().unix_timestamp() <= 0 {
            return Err("Check the system clock.");
        }
        Ok(())
    }
    pub fn create() -> Vault {
        Vault(KdbxFile::new(Database::new("Personal".into())))
    }
    pub fn open(bytes: &[u8], password: String, keyfile: &[u8]) -> Result<Vault> {
        let file = read_kdbx_bytes(bytes, &credentials(password, keyfile)?)
            .map_err(|_| "Cannot unlock this KDBX. Check the file, password and key file.")?;
        let mut ids = std::collections::HashSet::from([file.database.root().uuid()]);
        if !file
            .database
            .root()
            .descendant_uuids()
            .into_iter()
            .all(|i| ids.insert(i))
        {
            return Err("Conflicting vault identifiers.");
        }
        Ok(Vault(file))
    }
    pub fn fork(&self) -> Vault {
        Vault(self.0.clone())
    }
    pub fn export(&self, password: String, keyfile: &[u8]) -> Result<Vec<u8>> {
        let key = credentials(password, keyfile)?;
        let mut file = self.0.clone();
        manage::version::prepare_version(&mut file)?;
        write_kdbx_bytes(&file, &key).map_err(|_| "Cannot encrypt this vault.")
    }
    pub fn search(&self, input: &str) -> String {
        let mut ids = Vec::new();
        collect(
            self.0.database.root(),
            &pvault_search::Query::parse(input),
            &mut ids,
        );
        json!(ids).to_string()
    }
    pub fn summary(&self) -> String {
        let db = &self.0.database;
        let (mut groups, mut entries) = (vec![], vec![]);
        summarize(
            db.root(),
            db.meta().recycle_bin(),
            false,
            0,
            &mut groups,
            &mut entries,
        );
        json!({"groups":groups,"entries":entries,"binEnabled":db.meta().recycle_bin_enabled()})
            .to_string()
    }
    pub fn secret(&self, uuid: &str, key: &str) -> Result<String> {
        let e = self.entry(uuid)?;
        if key == "Password" {
            return Ok(e.password().expose_secret().to_owned());
        }
        if key == ARCHIVE_FIELD {
            return Err(MISSING);
        }
        e.custom_fields()
            .get(key)
            .map(|v| v.to_string())
            .ok_or(MISSING)
    }
    pub fn attachment(&self, uuid: &str, n: usize) -> Result<Vec<u8>> {
        Ok(self
            .entry(uuid)?
            .attachments()
            .get(n)
            .ok_or(MISSING)?
            .data()
            .to_vec())
    }
    pub fn merge(&mut self, other: &Vault) -> Result<()> {
        manage::merge_logins(&mut self.0.database, &other.0.database)
    }
    pub fn apply(&mut self, command: &str, bytes: &[u8]) -> Result<String> {
        let v: Value = serde_json::from_str(command).map_err(|_| INVALID)?;
        if v["op"] == "save" {
            return save(&mut self.0.database, &v).map(|id| id.to_string());
        }
        let uuid = id(text(&v, "id")?)?;
        let item = if v["group"] == true {
            Item::Folder(uuid)
        } else {
            Item::Login(uuid)
        };
        let change = action(&v, item, bytes)?;
        change
            .apply(&mut self.0.database, None)
            .map(|n| n.to_string())
    }
}
impl Vault {
    fn entry(&self, uuid: &str) -> Result<&Entry> {
        self.0
            .database
            .root()
            .entry_by_uuid(id(uuid)?)
            .filter(visible)
            .ok_or(MISSING)
    }
}
fn action(v: &Value, item: Item, bytes: &[u8]) -> Result<Change> {
    let op = text(v, "op")?;
    match op {
        "trash" => Ok(Change::Trash(item)),
        "restore" => Ok(Change::Restore(item)),
        "purge" => Ok(Change::Purge(item)),
        _ => named_action(op, v, item, bytes),
    }
}
fn named_action(op: &str, v: &Value, item: Item, bytes: &[u8]) -> Result<Change> {
    let uuid = item.id();
    Ok(match op {
        "create" => Change::Create(uuid, text(v, "name")?.into()),
        "rename" => Change::Rename(uuid, text(v, "name")?.into()),
        "move" => Change::Move(item, id(text(v, "target")?)?),

        op => return entry_action(op, v, uuid, bytes),
    })
}
fn entry_action(op: &str, v: &Value, uuid: Uuid, bytes: &[u8]) -> Result<Change> {
    Ok(match op {
        "duplicate" => Change::Duplicate(uuid),
        "version" => Change::Version(uuid, index(v)?),
        "field" => Change::Field(
            uuid,
            text(v, "key")?.into(),
            v["value"].as_str().map(str::to_owned),
        ),
        "attach" => return attach(uuid, v, bytes),
        "detach" => Change::Detach(uuid, index(v)?),
        _ => return Err(INVALID),
    })
}
fn attach(uuid: Uuid, v: &Value, bytes: &[u8]) -> Result<Change> {
    if bytes.len() > 10 * 1024 * 1024 {
        return Err(INVALID);
    }
    Ok(Change::Attach(
        uuid,
        Attachment::new(text(v, "name")?.into(), bytes.to_vec()),
    ))
}
fn save(db: &mut Database, v: &Value) -> Result<Uuid> {
    let title = text(v, "title")?.trim();
    if title.is_empty() {
        return Err("Enter a title.");
    }
    let e = target(db, v, title)?;
    update(e, title, v)?;
    Ok(e.uuid())
}
fn target<'a>(db: &'a mut Database, v: &Value, title: &str) -> Result<&'a mut Entry> {
    let limits = db.meta().history_limits();
    let e = if let Some(s) = v["id"].as_str().filter(|s| !s.is_empty()) {
        let uuid = id(s)?;
        if db.in_recycle_bin(uuid) {
            return Err(MISSING);
        }
        let e = db
            .root_mut()
            .entry_by_uuid_mut(uuid)
            .filter(|e| !e.custom_fields().contains_key(ARCHIVE_FIELD))
            .ok_or(MISSING)?;
        e.begin_update(limits);
        e
    } else {
        let folder = id(text(v, "folder")?)?;
        if db.in_recycle_bin(folder) {
            return Err(MISSING);
        }
        let entries = db
            .root_mut()
            .group_by_uuid_mut(folder)
            .ok_or(MISSING)?
            .entries_mut();
        entries.push(Entry::new(title.into()));
        entries.last_mut().ok_or(MISSING)?
    };
    Ok(e)
}
fn update(e: &mut Entry, title: &str, v: &Value) -> Result<()> {
    e.set_title(title.into());
    e.set_username(text(v, "user")?.into());
    e.set_url(text(v, "url")?.trim().into());
    e.set_notes(text(v, "notes")?.into());
    e.set_tags(text(v, "tags")?);
    let password = text(v, "password")?;
    if !password.is_empty() {
        e.set_password(password.to_owned().into());
        e.set_protected("Password", true);
    }
    set_expiry(e, text(v, "expiry")?)?;
    if let Some(otp) = v["otp"].as_str().filter(|s| !s.is_empty()) {
        e.set_custom_field("otp".into(), otp.into(), true);
    }
    Ok(())
}
fn set_expiry(e: &mut Entry, expiry: &str) -> Result<()> {
    e.times_mut().expires = !expiry.is_empty();
    if !expiry.is_empty() && !e.times().expiry.to_iso().starts_with(expiry) {
        e.times_mut().expiry =
            Timestamp::parse(&format!("{expiry}T23:59:59Z")).ok_or("Invalid expiry date.")?;
    }
    Ok(())
}

#[wasm_bindgen]
pub fn weak(password: &str) -> bool {
    pvault_search::weak(password)
}
fn collect(g: &Group, q: &pvault_search::Query, ids: &mut Vec<Uuid>) {
    for e in g.entries().iter().filter(visible) {
        let row = pvault_search::Row {
            title: e.title(),
            user: e.username(),
            url: e.url(),
            group: g.name(),
        };
        if q.matches(&row, e) {
            ids.push(e.uuid());
        }
    }
    for child in g.groups() {
        collect(child, q, ids);
    }
}
