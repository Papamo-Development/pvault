use axum::{
    Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use hashlink::LinkedHashMap;
use sha2::{Digest, Sha256};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;
mod upstream;

type Key = [u8; 32];
type Icon = Option<Bytes>;
const DAY: u64 = 86400;
const CAPACITY: usize = 4096;
struct Proxy {
    cache: Mutex<LinkedHashMap<Key, (Instant, Icon)>>,
    workers: Semaphore,
    // Stripes coalesce concurrent requests without retaining hostnames.
    locks: [tokio::sync::Mutex<()>; 128],
}

impl Proxy {
    fn new() -> Self {
        Self {
            cache: Mutex::default(),
            workers: Semaphore::new(24),
            locks: std::array::from_fn(|_| tokio::sync::Mutex::new(())),
        }
    }
    fn cached(&self, key: &Key, now: Instant) -> Option<Icon> {
        let mut cache = self.cache.lock().ok()?;
        let (expires, icon) = cache.to_back(key)?;
        if *expires > now {
            return Some(icon.clone());
        }
        cache.remove(key);
        None
    }
    fn save(&self, key: Key, icon: Icon, now: Instant) {
        let ttl = if icon.is_some() { 30 * DAY } else { DAY };
        let Ok(mut cache) = self.cache.lock() else {
            return;
        };
        cache.insert(key, (now + Duration::from_secs(ttl), icon));
        if cache.len() > CAPACITY {
            cache.pop_front();
        }
    }
    async fn resolve(&self, host: &str) -> Result<Icon, StatusCode> {
        let key: Key = Sha256::digest(host).into();
        if let Some(icon) = self.cached(&key, Instant::now()) {
            return Ok(icon);
        }
        let _permit = self
            .workers
            .try_acquire()
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let _guard = self.locks[key[0] as usize % self.locks.len()].lock().await;
        if let Some(icon) = self.cached(&key, Instant::now()) {
            return Ok(icon);
        }
        let icon = upstream::get(host)
            .await
            .ok_or(StatusCode::BAD_GATEWAY)?
            .map(Bytes::from);
        self.save(key, icon.clone(), Instant::now());
        Ok(icon)
    }
}

async fn icon(State(proxy): State<Arc<Proxy>>, host: String) -> Result<Response, StatusCode> {
    if pvault_icons::domain(&host).as_deref() != Some(host.as_str()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let result = tokio::time::timeout(Duration::from_secs(5), proxy.resolve(&host))
        .await
        .map_err(|_| StatusCode::GATEWAY_TIMEOUT)??;
    let data = result.ok_or(StatusCode::NOT_FOUND)?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        data,
    )
        .into_response())
}

fn router(proxy: Arc<Proxy>) -> Router {
    Router::new()
        .route("/v1/icon", post(icon))
        .layer(DefaultBodyLimit::max(253))
        .with_state(proxy)
}
#[tokio::main]
async fn main() -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:47839").await?;
    axum::serve(listener, router(Arc::new(Proxy::new()))).await
}

#[cfg(test)]
mod tests;
