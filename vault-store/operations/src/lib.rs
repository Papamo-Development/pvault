//! Operations on a private working copy. Publish only after successful validation.
pub mod version;
use keepassxcr::{
    Database, Entry, Group,
    model::{Attachment, Removal, Times, Timestamp},
};
use uuid::Uuid;

const MISSING: &str = "The item is no longer available.";
pub const ARCHIVE_FIELD: &str = "pVault.SMS.v1";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Login(Uuid),
    Folder(Uuid),
}
impl Item {
    pub fn id(self) -> Uuid {
        match self {
            Self::Login(id) | Self::Folder(id) => id,
        }
    }
    fn previous(self, root: &Group) -> Option<Uuid> {
        match self {
            Self::Login(id) => root.entry_by_uuid(id)?.previous_parent_group(),
            Self::Folder(id) => root.group_by_uuid(id)?.previous_parent_group(),
        }
    }
}
pub enum Change {
    Create(Uuid, String),
    Rename(Uuid, String),
    Duplicate(Uuid),
    Move(Item, Uuid),
    Trash(Item),
    Restore(Item),
    Purge(Item),
    Version(Uuid, usize),
    Field(Uuid, String, Option<String>),
    Attach(Uuid, Attachment),
    Detach(Uuid, usize),
}
fn name(input: String) -> Result<String, &'static str> {
    let name = input.trim();
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err("Enter a valid name.");
    }
    Ok(name.to_owned())
}
fn editable(db: &Database, item: Item, reserved: Option<Uuid>) -> Result<(), &'static str> {
    let root = db.root();
    let id = item.id();
    if Some(id) == reserved || Some(id) == db.meta().recycle_bin() || db.in_recycle_bin(id) {
        return Err(MISSING);
    }
    match item {
        Item::Login(id) => {
            let e = root.entry_by_uuid(id).ok_or(MISSING)?;
            if root.parent_of_entry(id) == reserved || e.custom_fields().contains_key(ARCHIVE_FIELD)
            {
                return Err("This entry is managed by pVault.");
            }
        }
        Item::Folder(id) => {
            root.group_by_uuid(id).ok_or(MISSING)?;
        }
    }
    Ok(())
}
fn relocate(db: &mut Database, item: Item, target: Uuid) -> Result<(), &'static str> {
    let ok = match item {
        Item::Login(id) => db.move_entry(id, target),
        Item::Folder(id) => db.move_group(id, target),
    };
    ok.then_some(())
        .ok_or("Choose a different group outside this subtree.")
}
fn remove(db: &mut Database, item: Item, permanent: bool) -> Result<(), &'static str> {
    if !permanent && !db.meta().recycle_bin_enabled() {
        return Err("The recycle bin is disabled.");
    }
    if permanent {
        match item {
            Item::Login(id) => {
                db.delete_entry(id).ok_or(MISSING)?;
            }
            Item::Folder(id) => {
                db.delete_group(id).ok_or(MISSING)?;
            }
        }
        return Ok(());
    }
    let result = match item {
        Item::Login(id) => db.recycle_entry(id),
        Item::Folder(id) => db.recycle_group(id),
    };
    if !matches!(result, Some(Removal::Recycled)) {
        return Err(MISSING);
    }
    Ok(())
}
fn duplicate(root: &mut Group, id: Uuid) -> Result<Uuid, &'static str> {
    let parent = root.parent_of_entry(id).ok_or(MISSING)?;
    let mut copy = root.entry_by_uuid(id).ok_or(MISSING)?.clone();
    let new = Uuid::new_v4();
    copy.set_uuid(new);
    copy.set_title(format!("{} (copy)", copy.title()));
    copy.history_mut().clear();
    copy.set_previous_parent_group(None);
    let old = *copy.times();
    *copy.times_mut() = Times {
        expiry: old.expiry,
        expires: old.expires,
        ..Times::now()
    };
    root.group_by_uuid_mut(parent)
        .ok_or(MISSING)?
        .entries_mut()
        .push(copy);
    Ok(new)
}
// The codec has no field removal method. Preserve all standard attributes,
// opaque XML, protection flags, attachments and history while dropping one key.
fn drop_field(e: &mut Entry, key: &str) -> Result<(), &'static str> {
    if !e.custom_fields().contains_key(key) {
        return Err(MISSING);
    }
    let mut out = Entry::with_uuid(e.uuid(), e.title().into());
    out.set_username(e.username().into());
    out.set_password(e.password().clone());
    out.set_url(e.url().into());
    out.set_notes(e.notes().into());
    out.set_tags(&e.tags().join(";"));
    out.set_previous_parent_group(e.previous_parent_group());
    *out.times_mut() = *e.times();
    for k in ["Title", "UserName", "Password", "URL", "Notes"] {
        out.set_protected(k, e.protected_fields().contains(k));
    }
    for (k, v) in e.custom_fields() {
        if k != key {
            out.set_custom_field(k.clone(), v.to_string(), e.protected_fields().contains(k));
        }
    }
    *out.history_mut() = std::mem::take(e.history_mut());
    *out.extra_mut() = std::mem::take(e.extra_mut());
    *out.attachments_mut() = std::mem::take(e.attachments_mut());
    *e = out;
    Ok(())
}
fn field(e: &mut Entry, key: String, value: Option<String>) -> Result<(), &'static str> {
    let key = name(key)?;
    if [
        "Title",
        "UserName",
        "Password",
        "URL",
        "Notes",
        ARCHIVE_FIELD,
    ]
    .iter()
    .any(|k| k.eq_ignore_ascii_case(&key))
    {
        return Err("Choose a non-reserved field name.");
    }
    match value {
        Some(v) => e.set_custom_field(key, v, true),
        None => drop_field(e, &key)?,
    }
    Ok(())
}
fn revise(db: &mut Database, id: Uuid, change: Change) -> Result<(), &'static str> {
    let limits = db.meta().history_limits();
    let e = db.root_mut().entry_by_uuid_mut(id).ok_or(MISSING)?;
    let mut next = e.clone();
    match change {
        Change::Version(_, n) => {
            next = e.history().get(n).ok_or(MISSING)?.clone();
            next.set_uuid(id);
            next.set_previous_parent_group(e.previous_parent_group());
            next.times_mut().location_changed = e.times().location_changed;
        }
        other => other.edit_draft(&mut next)?,
    }
    e.begin_update(limits);
    next.times_mut().last_modification = e.times().last_modification;
    next.times_mut().last_access = e.times().last_access;
    *next.history_mut() = std::mem::take(e.history_mut());
    *e = next;
    Ok(())
}
impl Change {
    pub fn edit_draft(self, next: &mut Entry) -> Result<(), &'static str> {
        if self.item() != Item::Login(next.uuid())
            || next.custom_fields().contains_key(ARCHIVE_FIELD)
        {
            return Err(MISSING);
        }
        match self {
            Change::Field(_, k, v) => field(next, k, v)?,
            Change::Attach(_, a) => {
                if next.attachments().iter().any(|b| a.name() == b.name()) {
                    return Err("An attachment with this name already exists.");
                }
                next.attachments_mut().push(a)
            }
            Change::Detach(_, n) if n < next.attachments().len() => {
                next.attachments_mut().remove(n);
            }
            _ => return Err(MISSING),
        }
        Ok(())
    }
    fn item(&self) -> Item {
        match *self {
            Self::Create(id, _) | Self::Rename(id, _) => Item::Folder(id),
            Self::Move(i, _) | Self::Restore(i) | Self::Trash(i) | Self::Purge(i) => i,
            Self::Duplicate(id)
            | Self::Version(id, _)
            | Self::Field(id, ..)
            | Self::Attach(id, _)
            | Self::Detach(id, _) => Item::Login(id),
        }
    }
    pub fn apply(self, db: &mut Database, reserved: Option<Uuid>) -> Result<Uuid, &'static str> {
        let item = self.item();
        let id = item.id();
        if db.in_recycle_bin(id) && Some(id) != db.meta().recycle_bin() {
            match self {
                Self::Restore(_) => {
                    let target = item
                        .previous(db.root())
                        .filter(|g| editable(db, Item::Folder(*g), reserved).is_ok())
                        .unwrap_or(db.root().uuid());
                    relocate(db, item, target)?;
                }
                Self::Purge(_) => remove(db, item, true)?,
                _ => return Err(MISSING),
            }
            return Ok(id);
        }
        editable(db, item, reserved)?;
        self.apply_active(db, reserved, item)
    }
    fn apply_active(
        self,
        db: &mut Database,
        reserved: Option<Uuid>,
        item: Item,
    ) -> Result<Uuid, &'static str> {
        let id = item.id();
        match self {
            Self::Create(_, n) => return change_group(db, id, n, true),
            Self::Rename(_, n) => return change_group(db, id, n, false),
            Self::Duplicate(_) => return duplicate(db.root_mut(), id),
            Self::Move(_, target) => {
                editable(db, Item::Folder(target), reserved)?;
                relocate(db, item, target)?;
            }
            other => other.change_content(db, item)?,
        }
        Ok(id)
    }
    fn change_content(self, db: &mut Database, item: Item) -> Result<(), &'static str> {
        match self {
            Self::Trash(_) => remove(db, item, false),
            Self::Purge(_) if !db.meta().recycle_bin_enabled() => remove(db, item, true),
            other => revise(db, item.id(), other),
        }
    }
}

fn change_group(
    db: &mut Database,
    id: Uuid,
    n: String,
    create: bool,
) -> Result<Uuid, &'static str> {
    let group = db.root_mut().group_by_uuid_mut(id).ok_or(MISSING)?;
    let n = name(n)?;
    if create {
        let child = Group::new(n);
        let child_id = child.uuid();
        group.groups_mut().push(child);
        return Ok(child_id);
    }
    group.set_name(n);
    group.times_mut().last_modification = Timestamp::now();
    Ok(id)
}

/// Merge live records without importing another vault's linked Messages key
/// or turning deleted records into live ones. Never mutate the source.
pub fn merge_logins(target: &mut Database, source: &Database) -> Result<(), &'static str> {
    use keepassxcr::model::merge::{MergeMode, merge};
    let mut incoming = source.clone();
    if let Some(bin) = incoming.meta().recycle_bin() {
        incoming.root_mut().take_group_by_uuid(bin);
    }
    omit_archive(incoming.root_mut());
    let ids = incoming.root().descendant_uuids();
    if ids.iter().any(|id| {
        target.in_recycle_bin(*id)
            || target
                .root()
                .entry_by_uuid(*id)
                .is_some_and(|e| e.custom_fields().contains_key(ARCHIVE_FIELD))
    }) {
        return Err(
            "Restore conflicting items from the recycle bin or resolve managed entries first.",
        );
    }
    let mut work = target.clone();
    let stats = merge(&mut work, &incoming, MergeMode::KeepNewer);
    let root = work.root();
    let mut seen = std::collections::HashSet::from([root.uuid()]);
    if !root
        .descendant_uuids()
        .into_iter()
        .all(|id| seen.insert(id))
    {
        return Err("These vaults contain conflicting identifiers.");
    }
    if stats.is_empty() {
        return Err("The vault is already up to date.");
    }
    *target = work;
    Ok(())
}
fn omit_archive(group: &mut Group) {
    group
        .entries_mut()
        .retain(|e| !e.custom_fields().contains_key(ARCHIVE_FIELD));
    for g in group.groups_mut() {
        omit_archive(g);
    }
}
