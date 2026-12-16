use pvault_icons::thumbnail;
use std::net::IpAddr;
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
pub(super) async fn get(host: &str) -> Option<Option<Vec<u8>>> {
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
    let response = client
        .get(format!("https://{host}/favicon.ico"))
        .send()
        .await
        .ok()?;
    match response.status() {
        reqwest::StatusCode::NOT_FOUND | reqwest::StatusCode::GONE => return Some(None),
        reqwest::StatusCode::OK => (),
        _ => return None,
    }
    let data = pvault_icons::bounded_body(response).await?;
    Some(thumbnail(&data))
}

#[cfg(test)]
mod tests {
    use super::public;
    #[test]
    fn public_addresses_only() {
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
