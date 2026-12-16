use super::*;
use std::net::IpAddr;

pub(super) fn domain(value: &str) -> Option<String> {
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

// Use only public IPv4 and pin the validated address to this HTTPS connection.
fn public(ip: IpAddr) -> bool {
    let IpAddr::V4(ip) = ip else {
        return false;
    };
    let [a, b, c, _] = ip.octets();
    !ip.is_private()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_documentation()
        && !matches!(
            (a, b, c),
            (0, _, _)
                | (100, 64..=127, _)
                | (192, 0, 0)
                | (192, 88, 99)
                | (198, 18..=19, _)
                | (224..=255, _, _)
        )
}
pub(super) async fn get(host: &str) -> Option<Picture> {
    let addr = tokio::net::lookup_host((host, 443))
        .await
        .ok()?
        .find(|a| public(a.ip()))?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .resolve(host, addr)
        .build()
        .ok()?;
    let mut response = client
        .get(format!("https://{host}/favicon.ico"))
        .send()
        .await
        .ok()?;
    if response.status() != reqwest::StatusCode::OK {
        return None;
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if data.len() + chunk.len() > MAX_BYTES {
            return None;
        }
        data.extend_from_slice(&chunk);
    }
    picture(&data)
}

#[cfg(test)]
mod tests {
    use super::{domain, public};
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
        for ip in [
            "10.1.2.3",
            "172.16.0.4",
            "192.168.1.1",
            "127.0.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "::1",
            "0.0.0.0",
            "224.1.1.1",
        ] {
            assert!(!public(ip.parse().unwrap()));
        }
        assert!(public("1.1.1.1".parse().unwrap()));
    }
}
