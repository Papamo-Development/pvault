//! Client-side recovery of a password vault with the existing pSMS recovery kit.
use crate::save_new;
use bip39::{Language, Mnemonic};
use keepassxcr::{
    Credentials, KdbxFile,
    crypto::{CipherId, KdfConfig},
    format::KdbxVersion,
    zeroize::Zeroizing,
};
use pvault_wire as wire;
use ring::{aead, hkdf};
use std::{fs, path::Path};
use uuid::Uuid;

pub fn mnemonic_from_words(input: &str) -> std::result::Result<Mnemonic, &'static str> {
    let words = input
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    Mnemonic::parse_in(Language::English, words)
        .map_err(|_| "Check your recovery words and their order.")
}

type Result<T> = std::result::Result<T, &'static str>;
pub struct RecoveryKeys {
    outer: aead::LessSafeKey,
    inner: Credentials,
}

impl RecoveryKeys {
    pub fn from_phrase(phrase: &str, subject: Uuid) -> Result<Self> {
        let mnemonic = mnemonic_from_words(phrase)?;
        if mnemonic.word_count() != 24 {
            return Err("hosted vault backups require a 24-word recovery kit");
        }
        let entropy = Zeroizing::new(mnemonic.to_entropy());
        let salt = hkdf::Salt::new(hkdf::HKDF_SHA256, subject.as_bytes());
        let prk = salt.extract(&entropy);
        let derive = |label: &[u8]| -> Result<Zeroizing<[u8; 32]>> {
            let mut key = Zeroizing::new([0; 32]);
            prk.expand(&[label], &aead::AES_256_GCM)
                .map_err(|_| "key derivation failed")?
                .fill(key.as_mut())
                .map_err(|_| "key derivation failed")?;
            Ok(key)
        };
        let outer = derive(b"pVault hosted backup AES-GCM v1")?;
        let inner = derive(b"pVault hosted backup KDBX v1")?;
        use base64::Engine;
        Ok(Self {
            outer: aead::LessSafeKey::new(
                aead::UnboundKey::new(&aead::AES_256_GCM, outer.as_ref())
                    .map_err(|_| "invalid recovery key")?,
            ),
            inner: Credentials::password(
                base64::engine::general_purpose::STANDARD.encode(inner.as_ref()),
            ),
        })
    }

    pub fn seal(&self, mut file: KdbxFile, revision: i64) -> Result<Vec<u8>> {
        if revision < 1 {
            return Err("invalid revision");
        }
        // Only encrypted KDBX bytes are staged. Never include the user's local
        // vault password. The recovery copy can be restored under a new one.
        if file.version == KdbxVersion::V3_1 {
            file.version = KdbxVersion::V4_0;
        }
        file.kdf = KdfConfig::default_argon2id();
        file.cipher = CipherId::Aes256;
        let dir = tempfile::tempdir().map_err(|_| "cannot stage recovery copy")?;
        let path = dir.path().join("snapshot.kdbx");
        save_new(file, &self.inner, &path)?;
        if fs::metadata(&path)
            .map_err(|_| "cannot read snapshot")?
            .len()
            > (wire::LIMIT - 44) as u64
        {
            return Err("vault exceeds backup limit");
        }
        let mut data = fs::read(path).map_err(|_| "cannot read snapshot")?;
        let mut nonce = [0; wire::NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|_| "randomness unavailable")?;
        let mut out = Vec::from(wire::MAGIC.as_slice());
        out.extend(revision.to_be_bytes());
        self.outer
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(&out),
                &mut data,
            )
            .map_err(|_| "cannot seal backup")?;
        out.extend(nonce);
        out.extend(data);
        Ok(out)
    }

    fn authenticate<'a>(&self, envelope: &'a mut [u8]) -> Result<&'a [u8]> {
        wire::revision(envelope).ok_or("invalid backup envelope")?;
        let (header, rest) = envelope.split_at_mut(wire::HEADER_LEN);
        let (nonce, ciphertext) = rest.split_at_mut(wire::NONCE_LEN);
        self.outer
            .open_in_place(
                aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| "invalid nonce")?,
                aead::Aad::from(&*header),
                ciphertext,
            )
            .map(|v| &*v)
            .map_err(|_| "recovery words or backup authentication failed")
    }

    pub fn restore(
        &self,
        envelope: &mut [u8],
        destination: &Path,
        password: &Credentials,
    ) -> Result<()> {
        save_new(self.open(envelope)?, password, destination)
    }

    pub fn open(&self, envelope: &mut [u8]) -> Result<KdbxFile> {
        let ciphertext = self.authenticate(envelope)?;
        use std::io::Write;
        let mut snapshot =
            tempfile::NamedTempFile::new().map_err(|_| "cannot stage recovery copy")?;
        snapshot
            .write_all(ciphertext)
            .map_err(|_| "cannot stage recovery copy")?;
        let file = KdbxFile::open(snapshot.path(), &self.inner)
            .map_err(|_| "cannot open recovery copy")?;
        Ok(file)
    }
}

pub struct HostedBackup {
    client: reqwest::Client,
    endpoint: reqwest::Url,
}
pub struct Snapshot {
    pub subject: Uuid,
    pub revision: i64,
    pub envelope: Vec<u8>,
}

impl HostedBackup {
    pub fn connect(endpoint: &str, extra_ca: Option<&Path>) -> Result<Self> {
        let endpoint = reqwest::Url::parse(endpoint).map_err(|_| "invalid hosted URL")?;
        if endpoint.scheme() != "https"
            || endpoint.host_str().is_none()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
        {
            return Err("use an HTTPS password-vault endpoint");
        }
        let tls = Self::hybrid_tls(extra_ca)?;
        let client = reqwest::Client::builder()
            .use_preconfigured_tls(tls)
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(60))
            .build()
            .map_err(|_| "cannot create backup client")?;
        Ok(Self { client, endpoint })
    }

    fn hybrid_tls(extra_ca: Option<&Path>) -> Result<rustls::ClientConfig> {
        let mut provider = rustls::crypto::aws_lc_rs::default_provider();
        provider.kx_groups = vec![rustls::crypto::aws_lc_rs::kx_group::X25519MLKEM768];
        let mut roots =
            rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        if let Some(path) = extra_ca {
            use rustls::pki_types::{CertificateDer, pem::PemObject};
            roots
                .add(CertificateDer::from_pem_file(path).map_err(|_| "invalid server CA")?)
                .map_err(|_| "invalid server CA")?;
        }
        Ok(rustls::ClientConfig::builder_with_provider(provider.into())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|_| "cannot configure hybrid TLS")?
            .with_root_certificates(roots)
            .with_no_client_auth())
    }
    pub async fn fetch(&self, token: &str) -> Result<Snapshot> {
        self.fetch_changed(token, None)
            .await?
            .ok_or("invalid backup status")
    }
    pub async fn fetch_changed(
        &self,
        token: &str,
        known: Option<(Uuid, i64)>,
    ) -> Result<Option<Snapshot>> {
        let mut request = self.client.get(self.endpoint.clone()).bearer_auth(token);
        if let Some((_, revision)) = known {
            request = request.header("if-none-match", format!("\"{revision}\""));
        }
        let response = request
            .send()
            .await
            .map_err(|_| "cannot reach backup service over hybrid TLS")?;
        if response.status() == 304 {
            let (subject, revision) = known.ok_or("unexpected backup status")?;
            if response
                .headers()
                .get("x-pvault-subject")
                .and_then(|h| h.to_str().ok())
                != Some(&subject.to_string())
                || response.headers().get("etag").and_then(|h| h.to_str().ok())
                    != Some(&format!("\"{revision}\""))
            {
                return Err("backup account or revision changed");
            }
            return Ok(None);
        }
        Self::read_snapshot(response).await.map(Some)
    }
    async fn read_snapshot(mut response: reqwest::Response) -> Result<Snapshot> {
        let status = response.status();
        if status != 200 && status != 204 {
            return Err("backup service denied the read or is unavailable");
        }
        let subject = response
            .headers()
            .get("x-pvault-subject")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| Uuid::parse_str(s).ok())
            .ok_or("invalid backup account")?;
        let mut envelope = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| "incomplete backup download")?
        {
            if chunk.len() > wire::LIMIT - envelope.len() {
                return Err("backup exceeds size limit");
            }
            envelope.extend_from_slice(&chunk);
        }
        let revision = if status == 204 && envelope.is_empty() {
            0
        } else {
            wire::revision(&envelope).ok_or("invalid hosted backup")?
        };
        Ok(Snapshot {
            subject,
            revision,
            envelope,
        })
    }

    pub async fn upload(
        &self,
        token: &str,
        mut previous: Snapshot,
        expected: i64,
        keys: &RecoveryKeys,
        file: KdbxFile,
    ) -> Result<i64> {
        if expected != previous.revision {
            return Err("backup revision changed; restore or review the latest revision");
        }
        if expected != 0 {
            keys.authenticate(&mut previous.envelope)?;
        }
        let next = expected.checked_add(1).ok_or("revision limit reached")?;
        let sealed = keys.seal(file, next)?;
        let response = self
            .client
            .put(self.endpoint.clone())
            .bearer_auth(token)
            .header("x-pvault-subject", previous.subject.to_string())
            .body(sealed)
            .send()
            .await
            .map_err(|_| "upload outcome unknown; check backup status")?;
        match response.status().as_u16() {
            204 => Ok(next),
            409 => Err("backup revision changed; review the latest revision"),
            _ => Err("backup service refused upload"),
        }
    }
}
