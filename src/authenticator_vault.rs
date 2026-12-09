//! pSMS Autofill's authenticator vault for a self-hosted server: the same contract as Papamo's
//! `/v1/authenticator-vault?format=2`, one encrypted item per authenticator. The extension and
//! the desktop app encrypt each item with a key derived from the archive key before it leaves
//! the device, so this server only ever holds ciphertext it cannot open. The browser token
//! reads and writes it.
use crate::Archive;
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, State},
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS authenticator_vault(
    id INTEGER PRIMARY KEY CHECK(id=1), revision INTEGER NOT NULL, items TEXT NOT NULL)";
/// A self-hosted server has no plan; this only keeps one vault to a sensible size.
pub const LIMIT: usize = 50_000;
const MAX_BODY: usize = 32 * 1024 * 1024;
/// The largest JavaScript safe integer, which the extension can still compare exactly.
const MAX_REVISION: i64 = 9_007_199_254_740_991;

/// Why a write was refused, as an HTTP status.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    BadRequest,
    OverLimit,
    Conflict,
}

/// The stored revision and items, or revision 0 and none.
pub fn read(db: &Connection) -> rusqlite::Result<(i64, Vec<String>)> {
    let row: Option<(i64, String)> = db
        .query_row(
            "SELECT revision,items FROM authenticator_vault WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(row.map_or((0, Vec::new()), |(revision, items)| {
        (revision, serde_json::from_str(&items).unwrap_or_default())
    }))
}

/// Replaces the items when `revision` is still the stored one.
pub fn write(db: &mut Connection, body: &Value) -> rusqlite::Result<Result<(), Refused>> {
    let Some(revision) = body["revision"]
        .as_i64()
        .filter(|r| (0..MAX_REVISION).contains(r))
    else {
        return Ok(Err(Refused::BadRequest));
    };
    let Some(items) = body["items"].as_array() else {
        return Ok(Err(Refused::BadRequest));
    };
    if items.len() > LIMIT {
        return Ok(Err(Refused::OverLimit));
    }
    if !items.iter().all(|item| item.as_str().is_some_and(sealed)) {
        return Ok(Err(Refused::BadRequest));
    }
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if read(&tx)?.0 != revision {
        return Ok(Err(Refused::Conflict));
    }
    tx.execute(
        "INSERT INTO authenticator_vault(id,revision,items) VALUES(1,?1,?2)
         ON CONFLICT(id) DO UPDATE SET revision=excluded.revision,items=excluded.items",
        params![revision + 1, Value::Array(items.clone()).to_string()],
    )?;
    tx.commit()?;
    Ok(Ok(()))
}

/// Base64 of a 12-byte IV and at least an AES-GCM tag: what the clients' `seal` produces.
fn sealed(item: &str) -> bool {
    let body = item.trim_end_matches('=');
    item.len() >= 38
        && item.len() - body.len() <= 2
        && body
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}

fn allowed(archive: &Archive, headers: &HeaderMap) -> Result<(), StatusCode> {
    if archive.app_token(headers, "browser") {
        Ok(())
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

async fn get_vault(
    State(archive): State<Archive>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    allowed(&archive, &headers)?;
    let (revision, items) = archive.query(read).await?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"revision": revision, "items": items, "limit": LIMIT})),
    ))
}

async fn put_vault(
    State(archive): State<Archive>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<StatusCode, StatusCode> {
    allowed(&archive, &headers)?;
    let db = archive.db.clone();
    let result = tokio::task::spawn_blocking(move || {
        let mut conn = db.lock().map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        write(&mut conn, &body).map_err(|_| {
            eprintln!("Authenticator vault write failed");
            StatusCode::SERVICE_UNAVAILABLE
        })
    })
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)??;
    match result {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(Refused::BadRequest) => Err(StatusCode::BAD_REQUEST),
        Err(Refused::OverLimit) => Err(StatusCode::UNPROCESSABLE_ENTITY),
        Err(Refused::Conflict) => Err(StatusCode::CONFLICT),
    }
}

/// Its own body limit: 5,000 sealed items are well over the archive's 64 KB.
pub fn routes(prefix: &str) -> Router<Archive> {
    Router::new()
        .route(
            &format!("{prefix}/authenticator-vault"),
            get(get_vault).put(put_vault),
        )
        .layer(DefaultBodyLimit::max(MAX_BODY))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db
    }
    const ITEM: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    #[test]
    fn writes_follow_the_revision() {
        let mut db = db();
        assert_eq!(read(&db).unwrap(), (0, vec![]));
        let first = json!({"revision": 0, "items": [ITEM]});
        assert_eq!(write(&mut db, &first).unwrap(), Ok(()));
        assert_eq!(read(&db).unwrap(), (1, vec![ITEM.to_owned()]));
        // Another device wrote first.
        assert_eq!(write(&mut db, &first).unwrap(), Err(Refused::Conflict));
        let second = json!({"revision": 1, "items": []});
        assert_eq!(write(&mut db, &second).unwrap(), Ok(()));
        assert_eq!(read(&db).unwrap(), (2, vec![]));
    }

    #[test]
    fn refuses_anything_but_sealed_items() {
        let mut db = db();
        for body in [
            json!({"revision": 0}),
            json!({"revision": -1, "items": []}),
            json!({"revision": "0", "items": []}),
            json!({"revision": 0, "items": ["otpauth://totp/A?secret=JBSWY3DPEHPK3PXP"]}),
            json!({"revision": 0, "items": ["AAAA"]}),
            json!({"revision": 0, "items": [1]}),
        ] {
            assert_eq!(write(&mut db, &body).unwrap(), Err(Refused::BadRequest));
        }
        let many = json!({"revision": 0, "items": vec![ITEM; LIMIT + 1]});
        assert_eq!(write(&mut db, &many).unwrap(), Err(Refused::OverLimit));
        assert_eq!(read(&db).unwrap().0, 0);
    }
}
