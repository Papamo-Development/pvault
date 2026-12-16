//! SHA-1 is the HIBP range lookup format only. Never use it for storage or reuse detection.
use super::*;
use reqwest::{Client, StatusCode};
use ring::digest::{SHA1_FOR_LEGACY_USE_ONLY, digest};
use std::collections::BTreeMap;

type Suffix = Zeroizing<String>;
#[derive(Default)]
pub(super) struct Batch(BTreeMap<String, Vec<(Uuid, Suffix)>>);

impl Batch {
    pub fn add(&mut self, id: Uuid, password: &str) {
        let hash = digest(&SHA1_FOR_LEGACY_USE_ONLY, password.as_bytes());
        let mut hex = Zeroizing::new(String::with_capacity(40));
        for b in hash.as_ref() {
            use std::fmt::Write;
            write!(hex, "{b:02X}").unwrap();
        }
        let suffix = Zeroizing::new(hex.split_off(5));
        self.0
            .entry(hex.to_string())
            .or_default()
            .push((id, suffix));
    }

    pub async fn scan(self) -> Result<Vec<Uuid>, ()> {
        let client = Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|_| ())?;
        let mut hits = vec![];
        for (prefix, entries) in self.0 {
            let data = fetch(&client, &prefix).await?;
            let values = parse(&data)?;
            for (id, suffix) in entries {
                if values.contains(suffix.as_str()) {
                    hits.push(id);
                }
            }
        }
        Ok(hits)
    }
}

fn request(client: &Client, prefix: &str) -> reqwest::RequestBuilder {
    client
        .get(format!("https://api.pwnedpasswords.com/range/{prefix}"))
        .header("Add-Padding", "true")
        .header("User-Agent", "pVault")
}

async fn fetch(client: &Client, prefix: &str) -> Result<Vec<u8>, ()> {
    let mut response = request(client, prefix).send().await.map_err(|_| ())?;
    if response.status() != StatusCode::OK {
        return Err(());
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| ())? {
        if data.len() + chunk.len() > 256 * 1024 {
            return Err(());
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

fn parse(data: &[u8]) -> Result<std::collections::HashSet<&str>, ()> {
    let mut found = std::collections::HashSet::new();
    let body = std::str::from_utf8(data).map_err(|_| ())?;
    for line in body.lines() {
        let (suffix, count) = line.split_once(':').ok_or(())?;
        if suffix.len() != 35
            || !suffix
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_lowercase())
        {
            return Err(());
        }
        if count.parse::<u64>().map_err(|_| ())? > 0 {
            found.insert(suffix);
        }
    }
    if found.is_empty() {
        return Err(());
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn padded_anonymous_request_and_repeated_passwords() {
        let mut batch = Batch::default();
        for _ in 0..2 {
            batch.add(Uuid::new_v4(), "abc");
        }
        assert_eq!(batch.0.len(), 1);
        let (prefix, entries) = batch.0.first_key_value().unwrap();
        assert!(entries.len() == 2 && entries[0].1.len() == 35);
        let req = request(&Client::new(), prefix).build().unwrap();
        assert!(req.url().as_str() == "https://api.pwnedpasswords.com/range/A9993");
        assert!(
            req.headers()["Add-Padding"] == "true"
                && req.headers().len() == 2
                && req.body().is_none()
        );
        let body = format!("{}:3\r\n{}:0\r\n", entries[0].1.as_str(), "F".repeat(35));
        let matches = parse(body.as_bytes()).unwrap();
        assert!(matches.len() == 1 && matches.contains(entries[1].1.as_str()));
    }
    #[::core::prelude::v1::test]
    fn invalid_response_never_means_clean() {
        for body in [
            "",
            "error",
            "A:3",
            &format!("{}:0", "F".repeat(35)),
            &format!("{}:9999999999999999999999", "F".repeat(35)),
        ] {
            assert!(parse(body.as_bytes()).is_err());
        }
    }
}
