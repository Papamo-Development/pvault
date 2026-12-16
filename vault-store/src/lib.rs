pub mod backup;
mod local;
use keepassxcr::{Credentials, KdbxFile};
pub use local::LocalVault;
pub use pvault_operations as manage;
pub use pvault_operations::version::change_kdf;
use pvault_operations::version::prepare_version;
use std::path::Path;

/// Save a new encrypted file without replacing a vault that already exists.
pub fn save_new(
    file: KdbxFile,
    credentials: &Credentials,
    destination: &Path,
) -> Result<(), &'static str> {
    let (_directory, staged) = stage(file, credentials, destination)?;
    staged
        .persist_noclobber(destination)
        .map_err(|_| "cannot publish vault; choose a new writable path")?;
    Ok(())
}

fn stage(
    mut file: KdbxFile,
    credentials: &Credentials,
    destination: &Path,
) -> Result<(tempfile::TempDir, tempfile::TempPath), &'static str> {
    prepare_version(&mut file)?;
    // The codec replaces its output path. Stage inside a private directory,
    // then publish the completed ciphertext without clobbering concurrent saves.
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut staging_dir = tempfile::Builder::new();
    staging_dir.prefix(".pvault-stage-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        staging_dir.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let staging = staging_dir
        .tempdir_in(parent)
        .map_err(|_| "cannot stage vault")?;
    let staged = tempfile::NamedTempFile::new_in(staging.path())
        .map_err(|_| "cannot stage vault")?
        .into_temp_path();
    file.save(&*staged, credentials)
        .map_err(|_| "cannot encrypt or save vault")?;
    Ok((staging, staged))
}
