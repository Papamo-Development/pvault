use super::portable::{Items, Portable};
use super::*;
use pvault_store::backup::{HostedBackup, RecoveryKeys, Snapshot};

const CHANGED: &str = "Another device changed the vault. Sync and try again.";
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
    let keys = RecoveryKeys::from_phrase(&words, subject)?;
    let sms = Zeroizing::new(recovery::key_from_backup(&words)?);
    let inbox = relay::Relay::check(relay::HOSTED, &token, &sms)
        .map_err(|_| "Could not open Messages. Check the recovery words and your connection.")?;
    let session = Arc::new(Session {
        subject,
        token,
        keys,
        inbox: Arc::new(inbox),
        backup: HostedBackup::connect(&format!("{}/password-vault", relay::HOSTED), None)?,
        portable: Portable::new(&sms, grant)?,
    });
    runtime()?
        .block_on(session.fetch(None, Change::Refresh))?
        .ok_or(MISMATCH)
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
        if snapshot.revision == 0 {
            return Ok(KdbxFile::new(Database::new("Personal".into())));
        }
        self.keys.open(&mut snapshot.envelope)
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
        OpenVault::from_file(file, Source::Papamo(cloud))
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
