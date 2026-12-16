use super::*;
#[test]
fn cache_bounds_and_expiry() {
    let p = Proxy::new();
    let now = Instant::now();
    let key = [1; 32];
    p.save(key, None, now);
    assert_eq!(p.cached(&key, now), Some(None));
    assert_eq!(p.cached(&key, now + Duration::from_secs(DAY)), None);
    p.save(key, Some(Bytes::new()), now);
    assert!(
        p.cached(&key, now + Duration::from_secs(29 * DAY))
            .is_some()
    );
    assert!(
        p.cached(&key, now + Duration::from_secs(30 * DAY))
            .is_none()
    );
    for i in 0..=CAPACITY {
        p.save(Sha256::digest(i.to_le_bytes()).into(), None, now);
    }
    assert_eq!(p.cache.lock().unwrap().len(), CAPACITY);
}

#[tokio::test]
async fn anonymous_http_round_trip_from_shared_cache() {
    let proxy = Arc::new(Proxy::new());
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgba8(80, 80)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let data = pvault_icons::thumbnail(png.get_ref()).unwrap();
    assert_eq!(image::load_from_memory(&data).unwrap().width(), 64);
    proxy.save(
        Sha256::digest("example.org").into(),
        Some(Bytes::from(data.clone())),
        Instant::now(),
    );
    proxy.workers.close();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move { axum::serve(listener, router(proxy)).await.unwrap() });
    let url = format!("http://{addr}/v1/icon");
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    for _ in 0..2 {
        let r = client.post(&url).body("example.org").send().await.unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(r.headers()[header::CONTENT_TYPE], "image/png");
        assert!(!r.headers().contains_key(header::SET_COOKIE));
        assert_eq!(r.bytes().await.unwrap(), data);
    }
    for (input, status) in [
        ("example.org/path", 400),
        ("localhost", 400),
        ("example.net", 503),
        (&"a".repeat(254), 413),
    ] {
        assert_eq!(
            client
                .post(&url)
                .body(input.to_owned())
                .send()
                .await
                .unwrap()
                .status()
                .as_u16(),
            status
        );
    }
    task.abort();
}
