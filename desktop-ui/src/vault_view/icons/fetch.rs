use super::*;
pub(super) use pvault_icons::domain;

const ENDPOINT: &str = "https://icons.papamo.dev/v1/icon";

fn request(host: &str) -> Option<reqwest::RequestBuilder> {
    if domain(host).as_deref() != Some(host) {
        return None;
    }
    let client = reqwest::Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;
    Some(
        client
            .post(ENDPOINT)
            .header("Content-Type", "text/plain")
            .body(host.to_owned()),
    )
}

// Only a confirmed miss gets a negative cache entry. Outages use initials for this session.
pub(super) async fn get(host: &str) -> Option<Option<Picture>> {
    let response = request(host)?.send().await.ok()?;
    match response.status() {
        reqwest::StatusCode::NOT_FOUND => return Some(None),
        reqwest::StatusCode::OK => (),
        _ => return None,
    }
    let data = pvault_icons::bounded_body(response).await?;
    picture(&data).map(Some)
}

#[cfg(test)]
mod tests {
    use super::{ENDPOINT, domain, request};
    #[test]
    fn only_hostname_goes_to_fixed_proxy() {
        let host = domain("https://example.org/path?query=1#fragment").unwrap();
        let req = request(&host).unwrap().build().unwrap();
        assert_eq!(req.url().as_str(), ENDPOINT);
        assert_eq!(req.body().unwrap().as_bytes(), Some(host.as_bytes()));
        assert!(!req.headers().contains_key("cookie"));
        assert!(!req.headers().contains_key("authorization"));
        assert!(request("example.org/path").is_none());
    }
}
