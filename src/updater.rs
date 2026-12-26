use base64::{Engine, engine::general_purpose::STANDARD};
use clap::Args;
use ring::signature::{ED25519, UnparsedPublicKey};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    error::Error,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const REPO: &str = "https://github.com/Papamo-Development/pvault/releases/download";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const DISPATCHED: &str = "PSMS_DISPATCHED";

#[derive(Args)]
pub struct Options {
    /// Report the latest stable version without downloading it.
    #[arg(long, conflicts_with = "prepare")]
    check: bool,
    /// Download and verify, leaving the active version unchanged.
    #[arg(long)]
    prepare: bool,
    #[arg(long,hide=true, conflicts_with_all=["check","prepare"])]
    restart: Option<String>,
}

#[derive(Deserialize)]
struct Manifest {
    version: String,
    files: HashMap<String, String>,
}
#[cfg(unix)]
fn elevated() -> bool {
    unsafe { libc::geteuid() == 0 || libc::geteuid() != libc::getuid() }
}
#[cfg(windows)]
fn elevated() -> bool {
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}
fn root() -> Result<PathBuf> {
    if elevated() {
        return Err("Run user updates from a non-elevated account. System services use the regional rollout.".into());
    }
    Ok(dirs::data_local_dir()
        .ok_or("No local data directory")?
        .join("papamo-sms")
        .join("updates")
        .join(platform()?))
}
fn platform() -> Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Ok("macos-arm64"),
        ("windows", "x86_64") => Ok("windows-x64"),
        ("linux", "x86_64") => Ok("linux-x64"),
        ("linux", "aarch64") => Ok("linux-arm64"),
        _ => Err("No update package for this platform".into()),
    }
}
fn stable(s: &str) -> Result<Version> {
    let v = Version::parse(s)?;
    if !(v.pre.is_empty() && v.build.is_empty()) || v.to_string() != s {
        return Err("Expected a stable release".into());
    }
    Ok(v)
}
fn active(root: &Path) -> Result<Option<Version>> {
    match fs::read_to_string(root.join("active")) {
        Ok(s) => Ok(Some(stable(s.trim())?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn executable(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}
/// The programs folder of the Mac app this was started from, or None outside one.
#[cfg(target_os = "macos")]
fn launched_from_app() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    let inside = macos.file_name()? == "MacOS"
        && app.extension()? == "app"
        && contents.join("Info.plist").is_file();
    inside.then(|| macos.to_path_buf())
}
/// Copies both programs before either replaces the old one.
#[cfg(target_os = "macos")]
fn replace_programs(from: &Path, macos: &Path) -> Option<()> {
    let names = ["psms", "psms-desktop"];
    for name in names {
        fs::copy(from.join(name), macos.join(format!(".{name}.new"))).ok()?;
    }
    for name in names {
        fs::rename(macos.join(format!(".{name}.new")), macos.join(name)).ok()?;
    }
    Some(())
}
/// Writes the version into the app's Info.plist. An app installed while it was called pSMS
/// also takes the pVault name in the Dock and menus.
#[cfg(target_os = "macos")]
fn label_app(plist: &Path, version: &str) {
    for (key, value) in [
        ("CFBundleShortVersionString", version),
        ("CFBundleVersion", version),
        ("CFBundleName", "pVault"),
        ("CFBundleDisplayName", "pVault"),
    ] {
        let _ = Command::new("/usr/bin/plutil")
            .args(["-replace", key, "-string", value])
            .arg(plist)
            .status();
    }
}
/// Copies the active version into the Mac app when this is the app's own launcher, so macOS
/// treats the window as pVault: its notifications with buttons, its Dock icon, and the
/// permissions granted to it. Both programs are copied before either replaces the old one,
/// then the app is signed again. Returns the app's updated CLI, or None to run the version
/// from the updates folder instead (an app the user cannot write to, or another launch is
/// already copying).
#[cfg(target_os = "macos")]
fn install_into_app(root: &Path, version: &Version) -> Option<PathBuf> {
    let macos = launched_from_app()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    let lock = fs::File::create(root.join("app.lock")).ok()?;
    lock.try_lock().ok()?;
    replace_programs(&root.join(version.to_string()), &macos)?;
    label_app(&contents.join("Info.plist"), &version.to_string());
    // Each program keeps its own signature, so a failed re-sign still leaves both runnable.
    let _ = Command::new("/usr/bin/codesign")
        .args(["--force", "--deep", "--sign", "-"])
        .arg(app)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    Some(macos.join("psms"))
}
/// All launchers select a complete version directory through one atomic pointer.
pub fn dispatch() -> Result<()> {
    // A launcher hands off once, so a mislabelled version cannot start itself forever.
    if std::env::var_os(DISPATCHED).is_some() {
        // Programs this one starts, such as a later update, still look for a newer version.
        // SAFETY: called first thing in main, before any other thread starts.
        unsafe { std::env::remove_var(DISPATCHED) };
        return Ok(());
    }
    let Ok(root) = root() else { return Ok(()) };
    let Some(v) = active(&root)? else {
        return Ok(());
    };
    if v <= stable(CURRENT)? {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    let program = install_into_app(&root, &v)
        .unwrap_or_else(|| root.join(v.to_string()).join(executable("psms")));
    #[cfg(not(target_os = "macos"))]
    let program = root.join(v.to_string()).join(executable("psms"));
    let mut child = Command::new(program);
    child.args(std::env::args_os().skip(1)).env(DISPATCHED, "1");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(child.exec().into())
    }
    #[cfg(not(unix))]
    {
        std::process::exit(child.status()?.code().unwrap_or(1))
    }
}
fn verified_manifest(data: &[u8], sig: &[u8], version: &Version) -> Result<Manifest> {
    let key = include_str!("../packaging/update-public.pem")
        .lines()
        .filter(|l| !l.starts_with('-'))
        .collect::<String>();
    let der = STANDARD.decode(key)?;
    let pubkey = der
        .strip_prefix(&[
            0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
        ])
        .ok_or("Invalid release key")?;
    UnparsedPublicKey::new(&ED25519, pubkey)
        .verify(data, sig)
        .map_err(|_| "Release signature verification failed")?;
    let manifest: Manifest = serde_json::from_slice(data)?;
    if stable(&manifest.version)? != *version {
        return Err("Release version mismatch".into());
    }
    Ok(manifest)
}
async fn fetch(http: &reqwest::Client, url: String, mut write: impl Write, max: u64) -> Result<()> {
    let mut res = http.get(url).send().await?.error_for_status()?;
    let mut count = 0;
    while let Some(chunk) = res.chunk().await? {
        count += chunk.len() as u64;
        if count > max {
            return Err("Update exceeds size limit".into());
        }
        write.write_all(&chunk)?;
    }
    Ok(())
}
fn digest(path: &Path) -> Result<String> {
    let mut h = Sha256::new();
    let mut file = fs::File::open(path)?;
    let mut buf = [0; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}
fn write_version(root: &Path, name: &str, version: &Version) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(root)?;
    write!(file, "{version}")?;
    file.as_file().sync_all()?;
    file.persist(root.join(name))?;
    Ok(())
}

// Before opening a window, activate the already verified download offline.
// dispatch() then forwards the original desktop/settings arguments to the new CLI.
pub async fn activate_prepared(db: &Path, server: &crate::cli::ServerOptions) -> Result<()> {
    let Ok(root) = root() else { return Ok(()) };
    let raw = match fs::read_to_string(root.join("pending")) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let version = stable(raw.trim())?;
    if version > stable(CURRENT)? {
        apply(
            Options {
                check: false,
                prepare: false,
                restart: Some(version.to_string()),
            },
            db,
            server,
            false,
        )
        .await?;
        dispatch()?;
    }
    Ok(())
}
pub async fn run(opts: Options, db: &Path, server: &crate::cli::ServerOptions) -> Result<()> {
    apply(opts, db, server, true).await
}
/// Creates the updates folder and holds its lock while one update runs.
fn update_lock(root: &Path) -> Result<fs::File> {
    fs::create_dir_all(root)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join("update.lock"))?;
    lock.try_lock().map_err(|_| "Another update is running")?;
    Ok(lock)
}
fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(300))
        .connect_timeout(Duration::from_secs(8))
        .user_agent("papamo-psms-updater")
        .build()?)
}
async fn latest_version(http: &reqwest::Client) -> Result<Version> {
    let mut latest = Vec::new();
    fetch(
        http,
        "https://api.github.com/repos/Papamo-Development/pvault/releases/latest".into(),
        &mut latest,
        512 * 1024,
    )
    .await?;
    let json: serde_json::Value = serde_json::from_slice(&latest)?;
    stable(
        json["tag_name"]
            .as_str()
            .and_then(|s| s.strip_prefix('v'))
            .ok_or("Invalid release tag")?,
    )
}
fn up_to_date(root: &Path, version: &Version) -> Result<bool> {
    Ok(*version <= stable(CURRENT)? || active(root)?.is_some_and(|v| v >= *version))
}
/// One release being installed: where its files come from and the folder they go into.
struct Release<'a> {
    http: &'a reqwest::Client,
    root: &'a Path,
    version: &'a Version,
    target: PathBuf,
    prefix: String,
}
impl Release<'_> {
    /// The signed manifest and its signature, from the version's folder when `cached`.
    async fn manifest(&self, cached: bool) -> Result<(Vec<u8>, Vec<u8>)> {
        if cached {
            return Ok((
                fs::read(self.target.join("update.json"))?,
                fs::read(self.target.join("update.sig"))?,
            ));
        }
        let (mut manifest, mut sig) = (Vec::new(), Vec::new());
        let prefix = &self.prefix;
        fetch(
            self.http,
            format!("{prefix}update.json"),
            &mut manifest,
            65536,
        )
        .await?;
        fetch(self.http, format!("{prefix}update.sig"), &mut sig, 64).await?;
        Ok((manifest, sig))
    }
    async fn download(&self, asset: &str, path: &Path, expected: &str) -> Result<()> {
        let mut f = fs::File::create(path)?;
        let url = format!("{}{asset}", self.prefix);
        fetch(self.http, url, &mut f, 300 * 1024 * 1024).await?;
        f.sync_all()?;
        drop(f);
        if digest(path)? != expected {
            return Err("Downloaded update failed verification".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    }
    /// Checks a program already in the version's folder, or downloads it into `temp`.
    async fn program(&self, name: &str, metadata: &Manifest, temp: &Path) -> Result<()> {
        let asset = executable(&format!("{name}-{}", platform()?));
        let expected = metadata
            .files
            .get(&asset)
            .ok_or("Missing asset in signed release")?;
        let file = executable(name);
        if !self.target.exists() {
            return self.download(&asset, &temp.join(file), expected).await;
        }
        if digest(&self.target.join(file))? != *expected {
            return Err("Cached update failed verification".into());
        }
        Ok(())
    }
    /// Puts every verified file in the version's folder in one step.
    async fn store(&self, metadata: &Manifest, manifest: Vec<u8>, sig: Vec<u8>) -> Result<()> {
        let temp = tempfile::tempdir_in(self.root)?;
        for name in ["psms", "psms-desktop"] {
            self.program(name, metadata, temp.path()).await?;
        }
        if !self.target.exists() {
            fs::write(temp.path().join("update.json"), manifest)?;
            fs::write(temp.path().join("update.sig"), sig)?;
            fs::rename(temp.path(), &self.target)?;
        }
        Ok(())
    }
    /// Points every launcher at this version, with the service stopped while it changes.
    fn activate(&self, db: &Path, server: &crate::cli::ServerOptions, running: bool) -> Result<()> {
        let mut marker = tempfile::NamedTempFile::new_in(self.root)?;
        write!(marker, "{}", self.version)?;
        marker.as_file().sync_all()?;
        if running {
            crate::daemon::stop(db)?;
        }
        if let Err(e) = marker.persist(self.root.join("active")) {
            if running {
                crate::daemon::init(db, server)?;
            }
            return Err(e.into());
        }
        Ok(())
    }
    /// Makes this the active version and starts it again if it was in use.
    fn switch(&self, db: &Path, server: &crate::cli::ServerOptions, window: bool) -> Result<()> {
        let running = crate::daemon::running_address(db)?.is_some();
        self.activate(db, server, running)?;
        self.relaunch(db, window, running)?;
        println!("Updated pVault to {}.", self.version);
        Ok(())
    }
    fn start(&self, db: &Path, command: &str) -> Result<std::process::ExitStatus> {
        Ok(Command::new(self.target.join(executable("psms")))
            .arg("--database")
            .arg(db)
            .arg(command)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()?)
    }
    /// Starts the new version again: the window when one was open, or only the service.
    fn relaunch(&self, db: &Path, window: bool, running: bool) -> Result<()> {
        // The Mac app reopens through macOS, so the Dock shows one pVault: after a moment, once
        // this window has quit and released the one-window lock.
        #[cfg(target_os = "macos")]
        if window && crate::native::in_app_bundle() {
            if running {
                self.start(db, "init")?;
            }
            return reopen_app();
        }
        if window || running {
            let status = self.start(db, if window { "desktop" } else { "init" })?;
            if !status.success() {
                return Err("Update installed; could not restart pVault".into());
            }
        }
        Ok(())
    }
}
#[cfg(target_os = "macos")]
fn reopen_app() -> Result<()> {
    Command::new("/bin/sh")
        .args([
            "-c",
            "sleep 2; /usr/bin/open -b \"$0\"",
            crate::native::BUNDLE_ID,
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    Ok(())
}
async fn apply(
    opts: Options,
    db: &Path,
    server: &crate::cli::ServerOptions,
    reopen: bool,
) -> Result<()> {
    let root = root()?;
    let _lock = update_lock(&root)?;
    let http = client()?;
    let version = match &opts.restart {
        Some(v) => stable(v)?,
        None => latest_version(&http).await?,
    };
    if up_to_date(&root, &version)? {
        if !opts.prepare {
            println!("pVault is up to date ({CURRENT}).")
        }
        return Ok(());
    }
    let release = Release {
        http: &http,
        root: &root,
        version: &version,
        target: root.join(version.to_string()),
        prefix: format!("{REPO}/v{version}/"),
    };
    install(&release, &opts, db, server, reopen).await
}
async fn install(
    release: &Release<'_>,
    opts: &Options,
    db: &Path,
    server: &crate::cli::ServerOptions,
    reopen: bool,
) -> Result<()> {
    let version = release.version;
    let (manifest, sig) = release.manifest(opts.restart.is_some()).await?;
    let metadata = verified_manifest(&manifest, &sig, version)?;
    if opts.check {
        println!("pVault {version} is available.");
        return Ok(());
    }
    release.store(&metadata, manifest, sig).await?;
    if opts.prepare {
        write_version(release.root, "pending", version)?;
        println!("{version}");
        return Ok(());
    }
    release.switch(db, server, reopen && opts.restart.is_some())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preparing_an_update_does_not_switch_a_running_installation() {
        let root = tempfile::tempdir().unwrap();
        let old = stable("0.1.14").unwrap();
        let new = stable("0.1.16").unwrap();
        write_version(root.path(), "active", &old).unwrap();
        write_version(root.path(), "pending", &stable("0.1.15").unwrap()).unwrap();
        write_version(root.path(), "pending", &new).unwrap();
        assert_eq!(active(root.path()).unwrap(), Some(old));
        assert_eq!(
            fs::read_to_string(root.path().join("pending")).unwrap(),
            new.to_string()
        );
    }
    #[test]
    fn rejects_invalid_release_and_signature() {
        assert!(stable("../1.0.0").is_err());
        assert!(stable("1.0.0-preview").is_err());
        assert!(verified_manifest(b"{}", &[0; 64], &stable("1.0.0").unwrap()).is_err());
    }
}
