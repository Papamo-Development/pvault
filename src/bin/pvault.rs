//! Interactive pVault prototype.
use clap::{Parser, Subcommand};
use dialoguer::{Input, Password};
use keepassxcr::{Credentials, Database, Entry, Group, KdbxFile};
use papamo_sms::vault::save_new;
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(about = "Create and inspect local KeePass-compatible vaults")]
struct Cli {
    /// Hosted backup API, including the /password-vault path.
    #[arg(
        long,
        global = true,
        default_value = "https://na.sms.papamo.dev/free/v1/password-vault"
    )]
    backup_url: String,
    /// Additional trusted CA for a private hosted endpoint.
    #[arg(long, global = true)]
    server_ca: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Re-encrypt an existing hosted SMS and authenticator export on this computer.
    MigrateKit {
        export: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Create a new empty vault.
    Create { vault: PathBuf },
    /// Add a login and save the result to a new file.
    Add {
        vault: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Copy one pAutofill Setup links (.txt) export into a new vault copy.
    CopyAuthenticator {
        vault: PathBuf,
        #[arg(long)]
        export: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Show the latest encrypted backup revision (zero for a new account).
    BackupStatus,
    /// Create a private 24-word recovery kit PDF on this device.
    RecoveryKit { output: PathBuf },
    /// Encrypt and upload a recovery copy using your existing pSMS recovery phrase.
    Backup {
        vault: PathBuf,
        #[arg(long)]
        expected_revision: i64,
    },
    /// Restore a hosted backup into a new KDBX file with a new local password.
    Restore {
        output: PathBuf,
        #[arg(long)]
        revision: i64,
    },
    /// List entry titles grouped by folder.
    List { vault: PathBuf },
}

fn prompt_secret(label: &str, confirm: bool) -> Result<String, &'static str> {
    let mut prompt = Password::new().with_prompt(label);
    if confirm {
        prompt = prompt.with_confirmation("Enter it again", "The two entries differ");
    }
    prompt.interact().map_err(|_| "password prompt cancelled")
}

fn unlock(path: &Path) -> Result<(KdbxFile, Credentials), &'static str> {
    let key = Credentials::password(prompt_secret("Vault password", false)?);
    let file =
        KdbxFile::open(path, &key).map_err(|_| "cannot open vault with these credentials")?;
    Ok((file, key))
}

fn list(group: &Group, path: &str) {
    for entry in group.entries() {
        println!("{path}/{}", entry.title().escape_default());
    }
    for child in group.groups() {
        list(child, &format!("{path}/{}", child.name().escape_default()));
    }
}

fn migrate(export: &Path, output: &Path) -> Result<(), &'static str> {
    use keepassxcr::zeroize::Zeroizing;
    let old = Zeroizing::new(prompt_secret("Original SMS kit", false)?);
    let new = Zeroizing::new(prompt_secret("New 24-word recovery phrase", true)?);
    let receipt = papamo_sms::rekey::reseal(export, output, &old, &new)?;
    println!("Encrypted replacement saved. SHA-256 {receipt}");
    Ok(())
}

/// Writes a new 24-word recovery kit PDF without replacing an existing file.
fn recovery_kit(output: &Path) -> Result<(), &'static str> {
    use keepassxcr::zeroize::Zeroizing;
    use std::io::Write;
    let mut entropy = Zeroizing::new([0u8; 32]);
    getrandom::fill(entropy.as_mut()).map_err(|_| "cannot generate recovery kit")?;
    let pdf = Zeroizing::new(papamo_sms::recovery::printable(
        entropy.as_ref(),
        "pVault",
        None,
    ));
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp =
        tempfile::NamedTempFile::new_in(parent).map_err(|_| "cannot create private kit")?;
    temp.write_all(&pdf)
        .and_then(|_| temp.as_file().sync_all())
        .map_err(|_| "cannot save kit")?;
    temp.persist_noclobber(output)
        .map_err(|_| "choose a new writable kit path")?;
    println!("Recovery kit saved. Keep it private and offline.");
    Ok(())
}

fn add(vault: &Path, output: &Path) -> Result<(), &'static str> {
    let (mut file, key) = unlock(vault)?;
    let title = Input::<String>::new()
        .with_prompt("Entry title")
        .interact_text()
        .map_err(|_| "title prompt cancelled")?;
    let mut entry = Entry::new(title);
    let username = Password::new()
        .with_prompt("Username (hidden)")
        .allow_empty_password(true)
        .interact()
        .map_err(|_| "username prompt cancelled")?;
    entry.set_username(username);
    entry.set_password(prompt_secret("Login password", true)?.into());
    file.database.root_mut().entries_mut().push(entry);
    save_new(file, &key, output)?;
    println!("Saved updated vault.");
    Ok(())
}

fn copy_authenticator(vault: &Path, export: &Path, output: &Path) -> Result<(), &'static str> {
    let (mut file, key) = unlock(vault)?;
    let entry = papamo_sms::authenticator_import::read_export(export)?;
    file.database.root_mut().entries_mut().push(entry);
    save_new(file, &key, output)?;
    println!("Saved vault with authenticator.");
    Ok(())
}

/// The hosted recovery copy, fetched with the owner's token.
struct Hosted {
    remote: papamo_sms::vault_backup::HostedBackup,
    token: keepassxcr::zeroize::Zeroizing<String>,
    snapshot: papamo_sms::vault_backup::Snapshot,
}

impl Hosted {
    async fn fetch(url: &str, server_ca: Option<&Path>) -> Result<Self, &'static str> {
        use keepassxcr::zeroize::Zeroizing;
        let remote = papamo_sms::vault_backup::HostedBackup::connect(url, server_ca)?;
        let token = Zeroizing::new(prompt_secret("Papamo owner session token", false)?);
        let snapshot = remote.fetch(&token).await?;
        Ok(Self {
            remote,
            token,
            snapshot,
        })
    }

    async fn run(self, command: Command) -> Result<(), &'static str> {
        match command {
            Command::BackupStatus => {
                println!("Backup revision {}", self.snapshot.revision);
                Ok(())
            }
            Command::Backup {
                vault,
                expected_revision,
            } => self.backup(&vault, expected_revision).await,
            Command::Restore { output, revision } => self.restore(&output, revision),
            _ => unreachable!(),
        }
    }

    fn keys(&self, confirm: bool) -> Result<papamo_sms::vault_backup::RecoveryKeys, &'static str> {
        let phrase = keepassxcr::zeroize::Zeroizing::new(prompt_secret(
            "Shared 24-word recovery phrase",
            confirm,
        )?);
        papamo_sms::vault_backup::RecoveryKeys::from_phrase(&phrase, self.snapshot.subject)
    }

    async fn backup(self, vault: &Path, expected_revision: i64) -> Result<(), &'static str> {
        if expected_revision != self.snapshot.revision {
            return Err("unexpected backup revision; check backup-status");
        }
        let (file, _) = unlock(vault)?;
        let keys = self.keys(self.snapshot.revision == 0)?;
        let rev = self
            .remote
            .upload(&self.token, self.snapshot, expected_revision, &keys, file)
            .await?;
        println!("Saved backup revision {rev}.");
        Ok(())
    }

    fn restore(mut self, output: &Path, revision: i64) -> Result<(), &'static str> {
        if revision == 0 || self.snapshot.revision != revision {
            return Err("requested backup revision is unavailable");
        }
        let keys = self.keys(false)?;
        let key = Credentials::password(prompt_secret("New local vault password", true)?);
        keys.restore(&mut self.snapshot.envelope, output, &key)?;
        println!("Restored revision {revision}.");
        Ok(())
    }
}

fn create(vault: &Path) -> Result<(), &'static str> {
    let key = Credentials::password(prompt_secret("New vault password", true)?);
    save_new(KdbxFile::new(Database::new("pVault".into())), &key, vault)?;
    println!("Vault created.");
    Ok(())
}

async fn run(cli: Cli) -> Result<(), &'static str> {
    match cli.command {
        Command::MigrateKit { export, output } => migrate(&export, &output),
        Command::RecoveryKit { output } => recovery_kit(&output),
        Command::Create { vault } => create(&vault),
        Command::Add { vault, output } => add(&vault, &output),
        Command::CopyAuthenticator {
            vault,
            export,
            output,
        } => copy_authenticator(&vault, &export, &output),
        Command::List { vault } => {
            let (file, _) = unlock(&vault)?;
            list(file.database.root(), "");
            Ok(())
        }
        command @ (Command::BackupStatus | Command::Backup { .. } | Command::Restore { .. }) => {
            Hosted::fetch(&cli.backup_url, cli.server_ca.as_deref())
                .await?
                .run(command)
                .await
        }
    }
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    match run(Cli::parse()).await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            std::process::ExitCode::FAILURE
        }
    }
}
