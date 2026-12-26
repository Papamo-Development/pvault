use super::portable::{Items, Portable};
use super::*;
use pvault_store::backup::{HostedBackup, RecoveryKeys, Snapshot};

const CHANGED: &str = "Another device changed the vault. Sync and try again.";
const SHORT_KIT: &str =
    "Use your 24-word kit here. A 12-word kit opens only your messages, in pVault on the web.";
const MISMATCH: &str = "The account or recovery kit has changed. Sign in again.";

pub(super) struct Session {
    pub(super) subject: Uuid,
    token: Zeroizing<String>,
    keys: RecoveryKeys,
    backup: HostedBackup,
    portable: Portable,
    pub inbox: Arc<relay::Relay>,
}
#[derive(Clone)]
pub(super) struct Cloud {
    pub session: Arc<Session>,
    pub revision: i64,
    pub authenticators: i64,
    pub group: Uuid,
    pub plus: bool,
}
pub(super) enum Change {
    Refresh,
    Password(Box<KdbxFile>),
    Authenticator(Zeroizing<String>),
}
fn runtime() -> Result<tokio::runtime::Runtime, &'static str> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "Could not start sync.")
}

pub(super) fn unlock(
    words: Zeroizing<String>,
    token: Zeroizing<String>,
    grant: hosted_login::SyncGrant,
) -> Result<OpenVault, &'static str> {
    let subject = grant.subject;
    let (kit_key, keys) = open_kit(&words, subject)?;
    let backup = HostedBackup::connect(&format!("{}/password-vault", relay::HOSTED), None)?;
    let runtime = runtime()?;
    let mut snapshot = runtime.block_on(backup.fetch(&token))?;
    let file = open_account(&keys, &mut snapshot, subject)?;
    let revision = snapshot.revision;
    let linked = linked_key(&file.database, subject)?;
    let sms = linked.as_ref().unwrap_or(&kit_key);
    let inbox = open_inbox(&token, sms, revision)?;
    let session = Arc::new(Session {
        subject,
        token,
        keys,
        inbox: Arc::new(inbox),
        backup,
        portable: Portable::new(sms, grant)?,
    });
    let items = runtime.block_on(session.portable.fetch())?;
    session.workspace(file, revision, items)
}

/// The messages key and password keys in a kit, which must be the 24-word one.
fn open_kit(words: &str, subject: Uuid) -> Result<(Zeroizing<String>, RecoveryKeys), &'static str> {
    let kit_key = Zeroizing::new(recovery::key_from_backup(words)?);
    if kit_key.len() == 32 {
        return Err(SHORT_KIT);
    }
    Ok((kit_key, RecoveryKeys::from_phrase(words, subject)?))
}

fn open_account(
    keys: &RecoveryKeys,
    snapshot: &mut Snapshot,
    subject: Uuid,
) -> Result<KdbxFile, &'static str> {
    if snapshot.subject != subject {
        return Err(MISMATCH);
    }
    open_backup(keys, snapshot)
}

/// Opens the messages with the account's key, or explains which kit is needed.
fn open_inbox(token: &str, sms: &str, revision: i64) -> Result<relay::Relay, &'static str> {
    relay::Relay::check(relay::HOSTED, token, sms).map_err(|error| {
        if error != relay::WRONG_KEY {
            "Could not reach your messages. Check your connection and sign in again."
        } else if revision > 0 {
            "This kit opens your passwords, but not your messages. Open pVault on the web with this kit and your older one first."
        } else {
            "This recovery kit doesn't open this account."
        }
    })
}

fn open_backup(keys: &RecoveryKeys, snapshot: &mut Snapshot) -> Result<KdbxFile, &'static str> {
    if snapshot.revision == 0 {
        return Ok(KdbxFile::new(Database::new("Personal".into())));
    }
    keys.open(&mut snapshot.envelope)
        .map_err(|_| "This recovery kit doesn't open this account.")
}

/// The address of the entry that keeps the messages key of an account that began with a 12-word
/// kit. The web vault writes it, so the 24-word kit alone opens everything.
fn link_mark(subject: Uuid) -> String {
    format!("pvault:messages-key/{subject}")
}
fn linked_key(db: &Database, subject: Uuid) -> Result<Option<Zeroizing<String>>, &'static str> {
    fn find<'a>(group: &'a Group, bin: Option<Uuid>, mark: &str) -> Option<&'a Entry> {
        if Some(group.uuid()) == bin {
            return None;
        }
        group
            .entries()
            .iter()
            .find(|e| e.url() == mark)
            .or_else(|| group.groups().iter().find_map(|g| find(g, bin, mark)))
    }
    let Some(entry) = find(db.root(), db.meta().recycle_bin(), &link_mark(subject)) else {
        return Ok(None);
    };
    let key = Zeroizing::new(entry.password().expose_secret().to_owned());
    if recovery::aes_key_bytes(&key).is_none() {
        return Err("The messages key saved in this vault is damaged.");
    }
    Ok(Some(key))
}

impl Session {
    async fn fetch(
        self: &Arc<Self>,
        previous: Option<&Cloud>,
        change: Change,
    ) -> Result<Option<OpenVault>, &'static str> {
        let items = self.portable.fetch().await?;
        let known = previous
            .filter(|old| {
                matches!(change, Change::Refresh)
                    && old.authenticators == items.revision
                    && old.plus == items.plus()
            })
            .map(|old| (self.subject, old.revision));
        let Some(snapshot) = self.backup.fetch_changed(&self.token, known).await? else {
            return Ok(None);
        };
        if snapshot.subject != self.subject {
            return Err(MISMATCH);
        }

        if let Some(old) = previous
            && !old.needs_update(snapshot.revision, items.revision, &change)?
            && old.plus == items.plus()
        {
            return Ok(None);
        }
        self.apply(previous, change, snapshot, items)
            .await
            .map(Some)
    }
    async fn apply(
        self: &Arc<Self>,
        previous: Option<&Cloud>,
        change: Change,
        mut snapshot: Snapshot,
        mut items: Items,
    ) -> Result<OpenVault, &'static str> {
        let mut revision = snapshot.revision;
        let file = match change {
            Change::Password(file) => {
                let old = previous.ok_or(CHANGED)?;
                if old.revision != revision {
                    return Err(CHANGED);
                }
                revision = self
                    .backup
                    .upload(&self.token, snapshot, revision, &self.keys, (*file).clone())
                    .await?;
                *file
            }
            Change::Authenticator(uri) => {
                let file = self.open(&mut snapshot)?;
                self.portable.append(&mut items, &uri).await?;
                file
            }
            Change::Refresh => self.open(&mut snapshot)?,
        };
        self.workspace(file, revision, items)
    }

    fn open(&self, snapshot: &mut Snapshot) -> Result<KdbxFile, &'static str> {
        open_backup(&self.keys, snapshot)
    }

    fn workspace(
        self: &Arc<Self>,
        mut file: KdbxFile,
        revision: i64,
        items: Items,
    ) -> Result<OpenVault, &'static str> {
        // This is a view of pAutofill. Never duplicate these records in a password backup.
        let mut group = Group::new("pAutofill".into());
        let plus = items.plus();
        for row in items.rows {
            let mut entry = Entry::new(String::new());
            entry.set_uuid(
                Uuid::parse_str(row["id"].as_str().ok_or(MISMATCH)?).map_err(|_| MISMATCH)?,
            );
            entry.set_custom_field(
                "otp".into(),
                row["uri"].as_str().ok_or(MISMATCH)?.into(),
                true,
            );
            group.entries_mut().push(entry);
        }
        let cloud = Cloud {
            session: self.clone(),
            revision,
            authenticators: items.revision,
            group: group.uuid(),
            plus,
        };
        file.database.root_mut().groups_mut().push(group);
        // The linked key stays in the file, so saving keeps it, but it is not a login to show.
        let mut vault = OpenVault::from_file(file, Source::Papamo(cloud))?;
        vault.hide(&link_mark(self.subject));
        Ok(vault)
    }
}

impl Cloud {
    fn needs_update(
        &self,
        revision: i64,
        authenticators: i64,
        change: &Change,
    ) -> Result<bool, &'static str> {
        if revision < self.revision || authenticators < self.authenticators {
            return Err(MISMATCH);
        }
        Ok(!matches!(change, Change::Refresh)
            || revision != self.revision
            || authenticators != self.authenticators)
    }
    pub fn sync(&self, change: Change) -> Result<Option<OpenVault>, &'static str> {
        runtime()?.block_on(self.session.fetch(Some(self), change))
    }
    pub fn save_passwords(&self, mut file: KdbxFile) -> Result<OpenVault, &'static str> {
        file.database
            .root_mut()
            .groups_mut()
            .retain(|g| g.uuid() != self.group);
        self.sync(Change::Password(Box::new(file)))?.ok_or(CHANGED)
    }
    pub fn update(
        &self,
        mut file: KdbxFile,
        entry: Entry,
        folder: Uuid,
        auth: bool,
    ) -> Result<OpenVault, &'static str> {
        let change = if auth {
            Change::Authenticator(
                entry
                    .custom_fields()
                    .get("otp")
                    .ok_or("Enter a setup link.")?
                    .clone(),
            )
        } else {
            let group = file
                .database
                .root_mut()
                .group_by_uuid_mut(folder)
                .ok_or("Choose a password group.")?;
            group.entries_mut().push(entry);
            return self.save_passwords(file);
        };
        self.sync(change)?.ok_or(CHANGED)
    }
}

#[cfg(test)]
mod tests;
