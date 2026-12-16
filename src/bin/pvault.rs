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

async fn run(cli: Cli) -> Result<(), &'static str> {
    match cli.command {
        Command::MigrateKit { export, output } => migrate(&export, &output)?,
        Command::RecoveryKit { output } => {
            use keepassxcr::zeroize::Zeroizing;
            use std::io::Write;
            let mut entropy = Zeroizing::new([0u8; 32]);
            getrandom::fill(entropy.as_mut()).map_err(|_| "cannot generate recovery kit")?;
            let pdf = Zeroizing::new(papamo_sms::recovery::printable(
                entropy.as_ref(),
                "pVault and pSMS",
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
        }
        Command::Create { vault } => {
            let key = Credentials::password(prompt_secret("New vault password", true)?);
            save_new(KdbxFile::new(Database::new("pVault".into())), &key, &vault)?;
            println!("Vault created.");
        }
        Command::Add { vault, output } => {
            let (mut file, key) = unlock(&vault)?;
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
            save_new(file, &key, &output)?;
            println!("Saved updated vault.");
        }
        Command::CopyAuthenticator {
            vault,
            export,
            output,
        } => {
            let (mut file, key) = unlock(&vault)?;
            let entry = papamo_sms::authenticator_import::read_export(&export)?;
            file.database.root_mut().entries_mut().push(entry);
            save_new(file, &key, &output)?;
            println!("Saved vault with authenticator.");
        }
        command @ (Command::BackupStatus | Command::Backup { .. } | Command::Restore { .. }) => {
            use keepassxcr::zeroize::Zeroizing;
            use papamo_sms::vault_backup::{HostedBackup, RecoveryKeys};
            let remote = HostedBackup::connect(&cli.backup_url, cli.server_ca.as_deref())?;
            let token = Zeroizing::new(prompt_secret("Papamo owner session token", false)?);
            let mut snapshot = remote.fetch(&token).await?;
            match command {
                Command::BackupStatus => println!("Backup revision {}", snapshot.revision),
                Command::Backup {
                    vault,
                    expected_revision,
                } => {
                    if expected_revision != snapshot.revision {
                        return Err("unexpected backup revision; check backup-status");
                    }
                    let (file, _) = unlock(&vault)?;
                    let phrase = Zeroizing::new(prompt_secret(
                        "Shared 24-word recovery phrase",
                        snapshot.revision == 0,
                    )?);
                    let keys = RecoveryKeys::from_phrase(&phrase, snapshot.subject)?;
                    let rev = remote
                        .upload(&token, snapshot, expected_revision, &keys, file)
                        .await?;
                    println!("Saved backup revision {rev}.");
                }
                Command::Restore { output, revision } => {
                    if revision == 0 || snapshot.revision != revision {
                        return Err("requested backup revision is unavailable");
                    }
                    let phrase =
                        Zeroizing::new(prompt_secret("Shared 24-word recovery phrase", false)?);
                    let keys = RecoveryKeys::from_phrase(&phrase, snapshot.subject)?;
                    let key =
                        Credentials::password(prompt_secret("New local vault password", true)?);
                    keys.restore(&mut snapshot.envelope, &output, &key)?;
                    println!("Restored revision {revision}.");
                }
                _ => unreachable!(),
            }
        }
        Command::List { vault } => {
            let (file, _) = unlock(&vault)?;
            list(file.database.root(), "");
        }
    }
    Ok(())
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
