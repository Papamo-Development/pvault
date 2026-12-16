//! Convert an account-scoped encrypted export on the kit owner's computer.
use crate::recovery::{aes_key_bytes, key_from_backup, mnemonic_from_words};
use base64::{Engine, engine::general_purpose::STANDARD};
use keepassxcr::zeroize::Zeroizing;
use ring::{aead, hkdf};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs::File, path::Path};
use uuid::Uuid;

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Bundle {
    subject: Uuid,
    source: String,
    sms: Vec<String>,
    authenticators: Vec<String>,
}

#[derive(Serialize)]
struct Replacement<'a> {
    #[serde(flatten)]
    bundle: &'a Bundle,
    input_digest: String,
    sms_writer: String,
    authenticator_writer: String,
}

// Bind the order of the original envelopes to the owner's replacement. The
// operator alone sees database row IDs, so compare this with its live inventory.
fn inventory_digest(bundle: &Bundle) -> String {
    let mut hash = Sha256::new();
    for items in [&bundle.sms, &bundle.authenticators] {
        hash.update((items.len() as u64).to_be_bytes());
        for item in items {
            hash.update(item.as_bytes());
            hash.update([0]);
        }
    }
    format!("{:x}", hash.finalize())
}

fn auth_key(device: &str, subject: &str) -> Result<Zeroizing<[u8; 32]>> {
    let salt = hkdf::Salt::new(hkdf::HKDF_SHA256, subject.as_bytes());
    let mut out = Zeroizing::new([0; 32]);
    salt.extract(device.as_bytes())
        .expand(
            &[b"papamo/pautofill/authenticator-vault/v1"],
            &aead::AES_256_GCM,
        )
        .and_then(|key| key.fill(out.as_mut()))
        .map_err(|_| "Cannot derive authenticator key.")?;
    Ok(out)
}

fn convert(items: &mut [String], old: &[u8; 32], new: &[u8; 32]) -> Result<()> {
    let cipher = |raw: &[u8]| {
        aead::UnboundKey::new(&aead::AES_256_GCM, raw)
            .map(aead::LessSafeKey::new)
            .map_err(|_| "Invalid key.")
    };
    let (open, seal) = (cipher(old)?, cipher(new)?);
    for item in items {
        let mut data = Zeroizing::new(
            STANDARD
                .decode(&*item)
                .map_err(|_| "Invalid encrypted record.")?,
        );
        let (iv, body) = data
            .split_at_mut_checked(12)
            .ok_or("Incomplete encrypted record.")?;
        let clear = open
            .open_in_place(
                aead::Nonce::try_assume_unique_for_key(iv).map_err(|_| "Invalid nonce.")?,
                aead::Aad::empty(),
                body,
            )
            .map_err(|_| "The original kit did not open every record.")?;
        let mut fresh = [0; 12];
        getrandom::fill(&mut fresh).map_err(|_| "Randomness unavailable.")?;
        let tag = seal
            .seal_in_place_separate_tag(
                aead::Nonce::assume_unique_for_key(fresh),
                aead::Aad::empty(),
                clear,
            )
            .map_err(|_| "Could not encrypt record.")?;
        let mut output = Vec::from(fresh);
        output.extend_from_slice(clear);
        output.extend_from_slice(tag.as_ref());
        *item = STANDARD.encode(output);
    }
    Ok(())
}

pub fn reseal(input: &Path, output: &Path, old: &str, new: &str) -> Result<String> {
    if mnemonic_from_words(new)?.word_count() != 24 {
        return Err("Enter the new 24-word recovery phrase.");
    }
    let old = Zeroizing::new(key_from_backup(old)?);
    if old.len() != 32 {
        return Err("Enter the original SMS kit.");
    }
    let new = Zeroizing::new(key_from_backup(new)?);
    let reader = File::open(input).map_err(|_| "Cannot open encrypted export.")?;
    let mut bundle: Bundle = serde_json::from_reader(std::io::BufReader::new(reader))
        .map_err(|_| "Invalid encrypted export.")?;
    let input_digest = inventory_digest(&bundle);
    let subject = bundle.subject.to_string();
    convert(
        &mut bundle.sms,
        &Zeroizing::new(aes_key_bytes(&old).ok_or("Invalid original key.")?),
        &Zeroizing::new(aes_key_bytes(&new).ok_or("Invalid new key.")?),
    )?;
    let old_auth = auth_key(&old, &subject)?;
    let new_auth = auth_key(&new, &subject)?;
    convert(&mut bundle.authenticators, &old_auth, &new_auth)?;
    let writer = |label: &[u8]| {
        let mut digest = Sha256::new();
        digest.update(label);
        digest.update(new.as_bytes());
        format!("{:x}", digest.finalize())
    };
    let replacement = Replacement {
        bundle: &bundle,
        input_digest,
        sms_writer: writer(b"pVault/sms-writer/v2:"),
        authenticator_writer: writer(b"pVault/authenticator-writer/v2:"),
    };
    save_replacement(output, &replacement)
}

fn save_replacement(output: &Path, replacement: &Replacement) -> Result<String> {
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(parent)
        .map_err(|_| "Cannot stage encrypted replacement.")?;
    serde_json::to_writer(&mut tmp, replacement)
        .map_err(|_| "Cannot write encrypted replacement.")?;
    tmp.as_file()
        .sync_all()
        .map_err(|_| "Cannot save replacement.")?;
    let mut digest = Sha256::new();
    std::io::copy(
        &mut tmp
            .reopen()
            .map_err(|_| "Cannot read staged replacement.")?,
        &mut digest,
    )
    .map_err(|_| "Cannot checksum replacement.")?;
    tmp.persist_noclobber(output)
        .map_err(|_| "Choose a new writable output path.")?;
    Ok(format!("{:x}", digest.finalize()))
}
