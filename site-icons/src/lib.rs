use std::io::Cursor;
pub const MAX_BYTES: usize = 256 * 1024;
pub fn domain(value: &str) -> Option<String> {
    let raw = value.trim();
    if raw.len() > 4096 || raw.contains(['\\', '\r', '\n', '\t']) {
        return None;
    }
    let parsed = if raw.contains("://") {
        url::Url::parse(raw)
    } else {
        url::Url::parse(&format!("https://{raw}"))
    }
    .ok()?;
    if !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
    {
        return None;
    }
    let host = parsed.domain()?.trim_end_matches('.');
    valid_host(host)
}
fn valid_host(host: &str) -> Option<String> {
    let suffix = host.rsplit_once('.')?.1;
    if host.len() > 253
        || matches!(
            suffix,
            "local"
                | "onion"
                | "test"
                | "localhost"
                | "invalid"
                | "internal"
                | "arpa"
                | "lan"
                | "home"
                | "example"
        )
    {
        return None;
    }
    host.split('.').all(valid_label).then(|| host.to_owned())
}
fn valid_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 63
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub async fn bounded_body(mut response: reqwest::Response) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if data.len() + chunk.len() > MAX_BYTES {
            return None;
        }
        data.extend_from_slice(&chunk);
    }
    Some(data)
}

pub fn thumbnail(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() > MAX_BYTES {
        return None;
    }
    let format = image::guess_format(data).ok()?;
    if !matches!(format, image::ImageFormat::Png | image::ImageFormat::Ico) {
        return None;
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(512);
    limits.max_image_height = Some(512);
    limits.max_alloc = Some(8 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    if decoded.width().max(decoded.height()) > 512 {
        return None;
    }
    let mut png = Cursor::new(Vec::new());
    decoded
        .thumbnail(64, 64)
        .write_to(&mut png, image::ImageFormat::Png)
        .ok()?;
    Some(png.into_inner())
}
#[cfg(test)]
mod tests {
    use super::domain;
    #[test]
    fn host_only_no_private_or_non_web_targets() {
        assert!(domain("Example.COM/path?q=1#part").as_deref() == Some("example.com"));
        assert!(domain("http://example.com/login").as_deref() == Some("example.com"));
        for value in [
            "",
            "localhost",
            "svc.local",
            "secret@example.com",
            "https://user:pass@example.com",
            "https://127.1",
            "https://[::1]",
            "https://site.org:8443",
            "file:///tmp/file",
            "otp://example.com",
        ] {
            assert!(domain(value).is_none());
        }
    }
}
