//! Read one portableTotpUri from pAutofill's single-account text export.
use keepassxcr::{Entry, zeroize::Zeroizing};
use percent_encoding::percent_decode_str;
use std::{fs::File, io::Read, path::Path};

const INVALID: &str = "select one account and export it as pAutofill Setup links (.txt)";
const MAX_EXPORT: u64 = 1024 * 1024;

pub fn read_export(path: &Path) -> Result<Entry, &'static str> {
    let file = File::open(path).map_err(|_| "cannot open setup links file")?;
    let mut text = Zeroizing::new(String::new());
    file.take(MAX_EXPORT + 1)
        .read_to_string(&mut text)
        .map_err(|_| INVALID)?;
    if text.len() as u64 > MAX_EXPORT {
        return Err(INVALID);
    }
    let uri = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(&text);
    let title = export_title(uri).ok_or(INVALID)?;
    let mut entry = Entry::new(title);
    entry.set_custom_field("otp".into(), uri.to_owned(), true);
    Ok(entry)
}

fn export_title(uri: &str) -> Option<String> {
    let (label, params) = uri.strip_prefix("otpauth://totp/")?.split_once('?')?;
    // portableTotpUri uses encodeURIComponent for the label. Decode only that
    // component: the setup key must never become part of the displayed title.
    let mut chars = label.bytes();
    while let Some(ch) = chars.next() {
        if ch == b'%' {
            if !(chars.next()?.is_ascii_hexdigit() && chars.next()?.is_ascii_hexdigit()) {
                return None;
            }
        } else if !(ch.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&ch)) {
            return None;
        }
    }
    let title = percent_decode_str(label).decode_utf8().ok()?;
    if title.trim().is_empty() || title.chars().any(char::is_control) {
        return None;
    }

    let (mut secret, mut algorithm, mut digits, mut period) = (false, false, false, false);
    for param in params.split('&') {
        let (name, value) = param.split_once('=')?;
        match name {
            "secret" if !secret && valid_export_key(value) => secret = true,
            "algorithm" if !algorithm && matches!(value, "SHA1" | "SHA256" | "SHA512") => {
                algorithm = true
            }
            "digits" if !digits && matches!(value, "6" | "7" | "8") => digits = true,
            "period"
                if !period
                    && value.bytes().all(|b| b.is_ascii_digit())
                    && (1..=3600).contains(&value.parse::<u32>().ok()?) =>
            {
                period = true
            }
            _ => return None,
        }
    }
    (secret && algorithm && digits && period).then(|| title.into_owned())
}

// Unpadded Base32 from whole bytes, as emitted by portableTotpUri.
fn valid_export_key(value: &str) -> bool {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    if !(2..=1024).contains(&value.len()) || !value.bytes().all(|b| ALPHABET.contains(&b)) {
        return false;
    }
    let unused = match value.len() % 8 {
        0 => 0,
        2 => 2,
        4 => 4,
        5 => 1,
        7 => 3,
        _ => return false,
    };
    ALPHABET
        .iter()
        .position(|b| Some(b) == value.as_bytes().last())
        .is_some_and(|last| last & ((1 << unused) - 1) == 0)
}
