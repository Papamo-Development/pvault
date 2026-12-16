pub mod backup;
mod local;
pub mod manage;
use keepassxcr::crypto::KdfConfig;
use keepassxcr::format::KdbxVersion;
use keepassxcr::{Credentials, Entry, Group, KdbxFile};
pub use local::LocalVault;
use std::path::Path;

fn entry_has_custom_data(entry: &Entry) -> bool {
    entry.extra().iter().any(|e| e.name() == "CustomData")
        || entry.history().iter().any(entry_has_custom_data)
}

fn group_has_custom_data(group: &Group) -> bool {
    group.extra().iter().any(|e| e.name() == "CustomData")
        || group.entries().iter().any(entry_has_custom_data)
        || group.groups().iter().any(group_has_custom_data)
}

fn entry_requires_41(entry: &Entry) -> Result<bool, &'static str> {
    if entry.previous_parent_group().is_some() {
        return Ok(true);
    }
    for flag in entry.extra().iter().filter(|e| e.name() == "QualityCheck") {
        let enabled: String =
            quick_xml::de::from_str(flag.xml()).map_err(|_| "invalid entry quality flag")?;
        if enabled.trim().eq_ignore_ascii_case("false") {
            return Ok(true);
        }
    }

    Ok(false)
}

// The codec preserves these optional XML elements verbatim. Inspect their
// values before dispatching to the legacy writer, which cannot encode 4.1.
fn group_requires_41(group: &Group) -> Result<bool, &'static str> {
    if !group.tags().is_empty() || group.previous_parent_group().is_some() {
        return Ok(true);
    }
    for entry in group.entries() {
        if entry_requires_41(entry)? {
            return Ok(true);
        }
    }
    for child in group.groups() {
        if group_requires_41(child)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn requires_41(db: &keepassxcr::Database) -> Result<bool, &'static str> {
    #[derive(serde::Deserialize, Default)]
    #[serde(default, rename_all = "PascalCase")]
    struct IconMetadata {
        name: String,
        last_modification_time: String,
    }
    for icon in db.meta().custom_icons() {
        let metadata: IconMetadata =
            quick_xml::de::from_str(icon.xml()).map_err(|_| "invalid custom icon metadata")?;
        if !metadata.name.is_empty() || !metadata.last_modification_time.trim().is_empty() {
            return Ok(true);
        }
    }
    group_requires_41(db.root())
}

/// Explicitly changing the KDF may downgrade a compatible database.
/// Applying header parameters alone must never change the reported version.
pub fn change_kdf(file: &mut KdbxFile, kdf: KdfConfig) -> Result<(), &'static str> {
    if matches!(file.version, KdbxVersion::Future4(_)) {
        return Err("newer KDBX version is read-only");
    }
    // Start at the oldest candidate, then apply the same feature checks as saves.
    file.version = if matches!(kdf, KdfConfig::Aes { legacy: true, .. }) {
        KdbxVersion::V3_1
    } else {
        KdbxVersion::V4_0
    };
    file.kdf = kdf;
    prepare_version(file)
}

fn needs_modern_format(file: &KdbxFile) -> bool {
    !matches!(file.kdf, KdfConfig::Aes { legacy: true, .. })
        || file.public_custom_data.is_some()
        || group_has_custom_data(file.database.root())
}

fn prepare_version(file: &mut KdbxFile) -> Result<(), &'static str> {
    match file.version {
        KdbxVersion::Future4(_) => return Err("cannot rewrite a newer KDBX version"),
        KdbxVersion::V3_0 => file.version = KdbxVersion::V3_1,
        _ => (),
    }
    if file.version != KdbxVersion::V4_1 && requires_41(&file.database)? {
        file.version = KdbxVersion::V4_1;
    } else if file.version == KdbxVersion::V3_1 && needs_modern_format(file) {
        file.version = KdbxVersion::V4_0;
    }
    if file.version.is_kdbx4()
        && let KdfConfig::Aes { legacy, .. } = &mut file.kdf
    {
        *legacy = false;
    }

    Ok(())
}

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
