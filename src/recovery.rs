pub(crate) use bip39::Mnemonic;
use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref, Str};

pub use pvault_store::backup::mnemonic_from_words;

/// A 24-word kit shares a root with pVault. Phones receive only this SMS key.
pub fn key_from_backup(value: &str) -> Result<String, &'static str> {
    let value = value.trim_end_matches(['\r', '\n']);
    if aes_key_bytes(value).is_some() {
        return Ok(value.to_owned());
    }
    let entropy = mnemonic_from_words(value)?.to_entropy();
    let bytes = match entropy.len() {
        16 => entropy,
        32 => {
            let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, &entropy);
            ring::hmac::sign(&key, b"pSMS archive encryption v2")
                .as_ref()
                .to_vec()
        }
        _ => return Err("Use a 12-word legacy kit or a 24-word recovery kit."),
    };
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn aes_key_bytes(value: &str) -> Option<[u8; 32]> {
    if value.is_ascii() && value.len() == 32 {
        return value.as_bytes().try_into().ok();
    }
    if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut key = [0; 32];
    for (i, b) in key.iter_mut().enumerate() {
        *b = u8::from_str_radix(&value[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(key)
}

fn text(c: &mut Content, x: f32, y: f32, size: f32, value: &str) {
    c.begin_text()
        .set_font(Name(b"Body"), size)
        .next_line(x, y)
        .show(Str(value.as_bytes()))
        .end_text();
}

pub fn printable(entropy: &[u8], authority: &str, username: Option<&str>) -> Vec<u8> {
    let mut pdf = Pdf::new();
    pdf.catalog(Ref::new(1)).pages(Ref::new(2));
    pdf.pages(Ref::new(2)).kids([Ref::new(3)]).count(1);
    let mut page = pdf.page(Ref::new(3));
    page.parent(Ref::new(2))
        .media_box(Rect::new(0., 0., 595., 842.))
        .contents(Ref::new(5));
    page.resources().fonts().pair(Name(b"Body"), Ref::new(4));
    page.finish();
    pdf.type1_font(Ref::new(4))
        .base_font(Name(b"Helvetica-Bold"));
    let mut c = Content::new();
    c.set_fill_rgb(0.06, 0.12, 0.13)
        .rect(0., 734., 595., 108.)
        .fill_nonzero();
    c.set_fill_rgb(0.76, 0.95, 0.3);
    text(&mut c, 44., 783., 28., "pVault");
    text(&mut c, 382., 783., 13., "ARCHIVE RECOVERY KIT");
    c.set_fill_rgb(1., 1., 1.);
    text(&mut c, 45., 760., 11., "Papamo Software");
    c.set_fill_rgb(0.06, 0.12, 0.13);
    text(&mut c, 45., 680., 30., "Your archive backup");
    if let Some(user) = username {
        text(&mut c, 45., 647., 13., &format!("Papamo account: {user}"));
    } else {
        text(&mut c, 45., 647., 13., "Self-hosted archive");
    }
    for (i, line) in authority.as_bytes().chunks(68).enumerate() {
        text(
            &mut c,
            45.,
            622. - i as f32 * 13.,
            11.,
            std::str::from_utf8(line).unwrap_or(""),
        );
    }
    c.set_fill_rgb(0.94, 0.96, 0.91)
        .rect(44., 274., 507., 264.)
        .fill_nonzero();
    c.set_fill_rgb(0.06, 0.12, 0.13);
    text(&mut c, 64., 507., 13., "RECOVERY PHRASE");
    for (i, word) in Mnemonic::from_entropy(entropy)
        .expect("fixed-size entropy")
        .words()
        .enumerate()
    {
        text(
            &mut c,
            64. + (i % 3) as f32 * 162.,
            480. - (i / 3) as f32 * if entropy.len() == 32 { 27. } else { 46. },
            15.,
            &format!("{:02}    {word}", i + 1),
        );
    }
    text(&mut c, 45., 223., 19., "Restore your archive");
    text(
        &mut c,
        45.,
        196.,
        12.,
        "Open your pVault archive and enter the words in the order shown.",
    );
    text(
        &mut c,
        45.,
        171.,
        12.,
        if entropy.len() == 32 {
            "These words unlock your encrypted SMS and password vault backups."
        } else {
            "Keep this sheet private. Anyone with it and your ciphertext can read your SMS."
        },
    );
    text(
        &mut c,
        45.,
        101.,
        13.,
        "Keep a separate backup of your database.",
    );
    text(
        &mut c,
        45.,
        78.,
        11.,
        "These words recover the encryption key. Your server holds the messages.",
    );
    pdf.stream(Ref::new(5), &c.finish());
    pdf.finish()
}
#[cfg(test)]
mod tests {
    #[test]
    fn restores_existing_ascii_key_from_standard_phrase() {
        let phrase = format!("{}about", "abandon ".repeat(11));
        assert_eq!(super::key_from_backup(&phrase).unwrap(), "00".repeat(16));
        assert!(super::key_from_backup(&"abandon ".repeat(12)).is_err());
        // The numbered list copied from a kit.
        let numbered = format!(
            "{}12about",
            (1..12)
                .map(|n| format!("{n:02}abandon"))
                .collect::<Vec<_>>()
                .concat()
        );
        assert_eq!(super::key_from_backup(&numbered).unwrap(), "00".repeat(16));
    }
}
