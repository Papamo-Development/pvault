//! File identity and revision for a local, unlocked KDBX session.
use super::{Credentials, KdbxFile, Path, stage};
use ring::digest::{Context, SHA256};
use std::{
    fs::{self, File},
    io::Read,
    path::PathBuf,
};

const CHANGED: &str =
    "The vault changed on disk. Reopen it before saving. Your changes were not written.";
const FAILED: &str = "Could not save the vault. Check file permissions and available space.";
const OPEN: &str = "Could not open this vault. Check the file and password.";

#[derive(Clone)]
pub struct LocalVault {
    path: PathBuf,
    revision: [u8; 32],
}

fn fingerprint(mut file: impl Read) -> Result<[u8; 32], &'static str> {
    let mut hash = Context::new(&SHA256);
    let mut buf = [0; 16384];
    loop {
        let read = file.read(&mut buf).map_err(|_| OPEN)?;
        if read == 0 {
            break;
        }
        hash.update(&buf[..read]);
    }
    Ok(hash
        .finish()
        .as_ref()
        .try_into()
        .expect("SHA-256 digest length"))
}

impl LocalVault {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn open(path: &Path, credentials: &Credentials) -> Result<(Self, KdbxFile), &'static str> {
        // Bind a symlink to the actual target selected at unlock.
        let path = path.canonicalize().map_err(|_| OPEN)?;
        if !path.is_file() {
            return Err(OPEN);
        }
        let revision = fingerprint(File::open(&path).map_err(|_| OPEN)?)?;
        let file = KdbxFile::open(&path, credentials).map_err(|_| OPEN)?;
        let vault = Self { path, revision };
        vault.check_revision()?;
        Ok((vault, file))
    }

    fn check_revision(&self) -> Result<(), &'static str> {
        let current = File::open(&self.path).map_err(|_| CHANGED)?;
        if fingerprint(current)? != self.revision {
            return Err(CHANGED);
        }
        Ok(())
    }

    pub fn save(
        &self,
        file: KdbxFile,
        credentials: &Credentials,
    ) -> Result<(Self, KdbxFile), &'static str> {
        self.check_revision()?;
        let (_directory, staged) = stage(file, credentials, &self.path)?;
        // Authenticate and parse the new ciphertext before replacing the original.
        let verified = KdbxFile::open(&*staged, credentials).map_err(|_| FAILED)?;
        let revision = fingerprint(File::open(&*staged).map_err(|_| FAILED)?)?;
        self.publish(staged)?;
        Ok((
            Self {
                path: self.path.clone(),
                revision,
            },
            verified,
        ))
    }

    fn publish(&self, staged: tempfile::TempPath) -> Result<(), &'static str> {
        let current = File::options()
            .read(true)
            .write(true)
            .open(&self.path)
            .map_err(|_| FAILED)?;
        current
            .try_lock()
            .map_err(|_| "The vault is busy. Try saving again.")?;
        let permissions = self.checked_permissions(&current)?;
        fs::set_permissions(&*staged, permissions).map_err(|_| FAILED)?;
        if fingerprint(&current)? != self.revision {
            return Err(CHANGED);
        }
        staged.persist(&self.path).map_err(|_| FAILED)?;
        #[cfg(unix)]
        if let Some(dir) = self.path.parent().and_then(|p| File::open(p).ok()) {
            let _ = dir.sync_all();
        }
        Ok(())
    }

    fn checked_permissions(&self, _current: &File) -> Result<fs::Permissions, &'static str> {
        let meta = fs::symlink_metadata(&self.path).map_err(|_| CHANGED)?;
        if !meta.is_file() || meta.permissions().readonly() {
            return Err(FAILED);
        }
        #[cfg(unix)]
        {
            // Other pVault writers lock the same inode before publishing.
            use std::os::unix::fs::MetadataExt;
            let locked = _current.metadata().map_err(|_| FAILED)?;
            if locked.dev() != meta.dev() || locked.ino() != meta.ino() {
                return Err(CHANGED);
            }
        }
        Ok(meta.permissions())
    }
}
