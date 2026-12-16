//! Local KDBX time-based one-time passwords. Never render the setup link.
use keepassxcr::zeroize::Zeroizing;
use ring::hmac;
use url::Url;

pub struct Account {
    pub label: String,
    pub period: u64,
    pub algorithm: &'static str,
    digits: u32,
    key: hmac::Key,
}

fn decode(secret: &str) -> Option<Zeroizing<Vec<u8>>> {
    if secret.len() > 1024 {
        return None;
    }
    let mut bytes = Zeroizing::new(Vec::new());
    let mut bits = 0;
    let mut buffer = 0u16;
    for ch in secret.trim_end_matches('=').bytes() {
        let value = match ch.to_ascii_uppercase() {
            letter @ b'A'..=b'Z' => letter - b'A',
            digit @ b'2'..=b'7' => digit - b'2' + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | value as u16;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
        }
    }
    (!bytes.is_empty() && bits < 5 && buffer & ((1 << bits) - 1) == 0).then_some(bytes)
}

fn has_extras(url: &Url) -> bool {
    !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.fragment().is_some()
}

fn algorithm(value: &str) -> Option<(&'static str, hmac::Algorithm)> {
    match value.to_ascii_uppercase().as_str() {
        "SHA1" => Some(("SHA-1", hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY)),
        "SHA256" => Some(("SHA-256", hmac::HMAC_SHA256)),
        "SHA512" => Some(("SHA-512", hmac::HMAC_SHA512)),
        _ => None,
    }
}

impl Account {
    pub fn parse(uri: &str) -> Option<Self> {
        if uri.len() > 8192 || uri.trim().chars().any(char::is_control) {
            return None;
        }
        let url = Url::parse(uri.trim()).ok()?;
        let label = Self::label(&url)?;
        Self::from_query(label, &url)
    }
    fn label(url: &Url) -> Option<String> {
        if url.scheme() != "otpauth" || url.host_str() != Some("totp") || has_extras(url) {
            return None;
        }
        let label = percent_encoding::percent_decode_str(url.path().strip_prefix('/')?)
            .decode_utf8()
            .ok()?
            .trim()
            .to_owned();
        if label.is_empty() || label.chars().any(char::is_control) {
            return None;
        }
        Some(label)
    }
    fn from_query(label: String, url: &Url) -> Option<Self> {
        let mut fields = std::collections::HashMap::new();
        for (name, value) in url.query_pairs() {
            if fields.insert(name, value).is_some() {
                return None;
            }
        }
        let get = |key: &str| fields.get(key).map(|v| v.as_ref());
        let digits = get("digits").unwrap_or("6").parse().ok()?;
        let period = get("period").unwrap_or("30").parse().ok()?;
        if !(6..=8).contains(&digits) || !(1..=3600).contains(&period) {
            return None;
        }
        let (algorithm, hash) = algorithm(get("algorithm").unwrap_or("SHA1"))?;
        let secret = get("secret")?;
        let key = hmac::Key::new(hash, &decode(secret)?);
        Some(Self {
            label,
            period,
            algorithm,
            digits,
            key,
        })
    }

    pub fn code(&self, seconds: u64) -> String {
        let mac = hmac::sign(&self.key, &(seconds / self.period).to_be_bytes());
        let bytes = mac.as_ref();
        let start = (bytes[bytes.len() - 1] & 15) as usize;
        let number =
            u32::from_be_bytes(bytes[start..start + 4].try_into().expect("fixed HMAC size"))
                & 0x7fff_ffff;
        format!(
            "{:0width$}",
            number % 10u32.pow(self.digits),
            width = self.digits as usize
        )
    }
    pub fn remaining(&self, seconds: u64) -> u64 {
        self.period - seconds % self.period
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rfc6238_and_rollover() {
        let account = Account::parse(
            "otpauth://totp/Example%3Auser?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&digits=8",
        )
        .unwrap();
        assert!(account.code(59) == "94287082");
        assert!(account.code(60) != account.code(59));
        assert_eq!((account.remaining(59), account.remaining(60)), (1, 30));
        assert!(Account::parse("otpauth://totp/Example?secret=AA&period=0").is_none());
        assert!(Account::parse("otpauth://hotp/Example?secret=AA").is_none());
    }

    #[test]
    fn non_default_rfc6238_vectors() {
        let account=Account::parse("otpauth://totp/Example?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZA&digits=8&algorithm=SHA256").unwrap();
        assert!(account.code(59) == "46119246");
        let account=Account::parse("otpauth://totp/Example?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQGEZDGNA&digits=8&algorithm=SHA512").unwrap();
        assert!(account.code(59) == "90693936");
    }
}
