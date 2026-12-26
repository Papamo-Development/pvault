//! pAutofill's counted vault. Keep each existing sealed row intact on append.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::{aead, hkdf};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const URL: &str = "https://autofill.papamo.dev/v1/authenticator-vault?format=2";
const INVALID: &str = "Could not open synced authenticators. Check your pVault recovery words.";
const UNAVAILABLE: &str = "Could not sync authenticators. Check the connection and sign in again.";
const LIMIT: usize = 16_100_000;

pub(super) struct Portable {
    key: aead::LessSafeKey,
    writer: String,
    token: Zeroizing<String>,
    client: reqwest::Client,
}
pub(super) struct Items {
    pub revision: i64,
    pub rows: Vec<Value>,
    sealed: Vec<String>,
    limit: usize,
}

impl Items {
    pub(super) fn plus(&self) -> bool {
        self.limit == 5000
    }
}
impl Portable {
    pub fn new(sms: &str, grant: hosted_login::SyncGrant) -> Result<Self, &'static str> {
        let salt = hkdf::Salt::new(hkdf::HKDF_SHA256, grant.subject.to_string().as_bytes());
        let key = salt
            .extract(sms.as_bytes())
            .expand(
                &[b"papamo/pautofill/authenticator-vault/v1"],
                &aead::AES_256_GCM,
            )
            .map_err(|_| INVALID)?
            .into();
        let client = reqwest::Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|_| UNAVAILABLE)?;
        let mut hash = Sha256::new();
        hash.update(b"pVault/authenticator-writer/v2:");
        hash.update(sms.as_bytes());
        Ok(Self {
            key: aead::LessSafeKey::new(key),
            writer: format!("{:x}", hash.finalize()),
            token: grant.authenticator,
            client,
        })
    }
    fn seal(&self, row: &Value) -> Result<String, &'static str> {
        let mut iv = [0u8; 12];
        getrandom::fill(&mut iv).map_err(|_| INVALID)?;
        let mut data =
            serde_json::to_vec(&json!({"version":1,"entries":[row]})).map_err(|_| INVALID)?;
        self.key
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(iv),
                aead::Aad::empty(),
                &mut data,
            )
            .map_err(|_| INVALID)?;
        Ok(STANDARD.encode([iv.as_slice(), &data].concat()))
    }
    fn open(&self, item: &str) -> Result<Vec<Value>, &'static str> {
        let mut bytes = Zeroizing::new(STANDARD.decode(item).map_err(|_| INVALID)?);
        if bytes.len() < 28 {
            return Err(INVALID);
        }
        let (iv, encrypted) = bytes.split_at_mut(12);
        let data = self
            .key
            .open_in_place(
                aead::Nonce::try_assume_unique_for_key(iv).map_err(|_| INVALID)?,
                aead::Aad::empty(),
                encrypted,
            )
            .map_err(|_| INVALID)?;
        let mut doc: Value = serde_json::from_slice(data).map_err(|_| INVALID)?;
        if doc["version"] != 1 {
            return Err(INVALID);
        }
        match doc["entries"].take() {
            Value::Array(rows) => Ok(rows),
            _ => Err(INVALID),
        }
    }
    pub async fn fetch(&self) -> Result<Items, &'static str> {
        let mut response = self
            .client
            .get(URL)
            .bearer_auth(self.token.as_str())
            .send()
            .await
            .map_err(|_| UNAVAILABLE)?;
        if response.status() != 200 {
            return Err(UNAVAILABLE);
        }
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| UNAVAILABLE)? {
            if chunk.len() > LIMIT - data.len() {
                return Err(INVALID);
            }
            data.extend_from_slice(&chunk);
        }
        self.decode(serde_json::from_slice(&data).map_err(|_| INVALID)?)
    }
    pub(super) fn decode(&self, doc: Value) -> Result<Items, &'static str> {
        let revision = doc["revision"]
            .as_i64()
            .filter(|r| *r >= 0)
            .ok_or(INVALID)?;
        let limit = doc["limit"]
            .as_u64()
            .filter(|n| matches!(n, 5 | 5000))
            .ok_or(INVALID)? as usize;
        let (rows, sealed) = self.unpack(&doc, revision)?;
        let mut ids = std::collections::HashSet::new();
        for row in &rows {
            let id = Uuid::parse_str(row["id"].as_str().ok_or(INVALID)?).map_err(|_| INVALID)?;
            if !ids.insert(id) || !row["uri"].is_string() || !row["sites"].is_array() {
                return Err(INVALID);
            }
        }
        Ok(Items {
            revision,
            rows,
            sealed,
            limit,
        })
    }
    fn unpack(
        &self,
        doc: &Value,
        revision: i64,
    ) -> Result<(Vec<Value>, Vec<String>), &'static str> {
        if !doc["items"].is_null() {
            let items = doc["items"].as_array().ok_or(INVALID)?;
            if items.len() > 5000 || !doc["ciphertext"].is_null() {
                return Err(INVALID);
            }
            return self.open_items(items);
        }
        if revision == 0 && doc["ciphertext"].is_null() {
            return Ok((vec![], vec![]));
        }
        let rows = self.open(doc["ciphertext"].as_str().ok_or(INVALID)?)?;
        let sealed = rows
            .iter()
            .map(|r| self.seal(r))
            .collect::<Result<_, _>>()?;
        Ok((rows, sealed))
    }
    fn open_items(&self, items: &[Value]) -> Result<(Vec<Value>, Vec<String>), &'static str> {
        let mut rows = Vec::new();
        let mut sealed = Vec::new();
        for item in items {
            let item = item.as_str().ok_or(INVALID)?;
            let mut row = self.open(item)?;
            if row.len() != 1 {
                return Err(INVALID);
            }
            rows.append(&mut row);
            sealed.push(item.to_owned());
        }
        Ok((rows, sealed))
    }
    pub async fn append(&self, items: &mut Items, uri: &str) -> Result<(), &'static str> {
        if items.rows.len() >= items.limit {
            return Err("Your authenticator plan limit has been reached.");
        }
        if items.rows.iter().any(|r| r["uri"] == uri) {
            return Err("This authenticator is already synced.");
        }
        let row = json!({"id":Uuid::new_v4().to_string(),"uri":uri,"sites":[]});
        items.sealed.push(self.seal(&row)?);
        let response = self
            .client
            .put(URL)
            .bearer_auth(self.token.as_str())
            .header("x-pvault-writer", &self.writer)
            .json(&json!({"revision":items.revision,"items":items.sealed}))
            .send()
            .await
            .map_err(|_| UNAVAILABLE)?;
        match response.status().as_u16() {
            200..=299 => {
                items.rows.push(row);
                items.revision += 1;
                Ok(())
            }
            409 => Err("Another device changed your authenticators. Sync and try again."),
            412 | 423 => {
                Err("Recovery kit changed or migration in progress. Reconnect when it finishes.")
            }
            _ => Err(UNAVAILABLE),
        }
    }
}
