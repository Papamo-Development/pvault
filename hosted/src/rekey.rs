//! Drain in-flight writes before switching an archive's recovery key. Every hosted
//! instance and the migration utility use the same PostgreSQL transaction lock.
use super::*;
use axum::{http::Method, response::IntoResponse};

pub(super) async fn write_transaction(
    conn: &mut deadpool_postgres::Client,
) -> Result<deadpool_postgres::Transaction<'_>, Failure> {
    conn.build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await
        .map_err(|_| DOWN)
}

pub(super) async fn fence(
    State(app): State<App>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let path = request.uri().path().trim_end_matches('/');
    let protected = [
        "messages", "contacts", "chats", "outbox", "sync", "pair", "archive", "phones", "checkin",
    ]
    .iter()
    .any(|part| path.split('/').any(|segment| segment == *part));
    if path.ends_with("/outbox/claim")
        || !protected
        || matches!(
            *request.method(),
            Method::GET | Method::HEAD | Method::OPTIONS
        )
    {
        return next.run(request).await;
    }
    let Ok(digest) = bearer(request.headers()) else {
        return DENIED.into_response();
    };
    let Ok(mut db) = app.fence_pool.get().await else {
        return DOWN.into_response();
    };
    let Ok(tx) = write_transaction(&mut db).await else {
        return DOWN.into_response();
    };
    let inbox = request
        .headers()
        .get("x-psms-inbox")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<i64>().ok());
    // Erase and unpair operate on the token owner regardless of inbox selection.
    let own = path.ends_with("/checkin")
        || path.contains("/contacts/")
        || path.ends_with("/archive")
        || (path.ends_with("/pair") && *request.method() == Method::DELETE);
    let target = if own {
        None
    } else {
        inbox.filter(|id| *id > 0)
    };
    let confirmed_reset = path.ends_with("/archive")
        && *request.method() == Method::DELETE
        && request
            .headers()
            .get("x-pvault-reset")
            .is_some_and(|v| v == "2");
    if let Err(status) = authorize(&tx, &digest, target, request.headers(), confirmed_reset).await {
        return status.into_response();
    }
    let result = next.run(request).await;
    drop(tx);
    result
}

// Called for the short database operation inside each outbox poll as well, so
// waiting for a new message never consumes a connection in the fence pool.
pub(super) async fn authorize(
    tx: &deadpool_postgres::Transaction<'_>,
    digest: &[u8],
    target: Option<i64>,
    headers: &HeaderMap,
    confirmed_reset: bool,
) -> Result<(), Failure> {
    let supplied = headers
        .get("x-pvault-writer")
        .map(|h| h.as_bytes())
        .unwrap_or_default();
    // Use a separate pool so an outstanding write never holds its handler's last connection.
    // Take the account lock before checking the fence in a new READ COMMITTED statement.
    let lock = tx
        .query_opt(
            "SELECT pg_advisory_xact_lock_shared(coalesce($2,account_id) # 726195442::bigint)
         FROM sessions WHERE digest=$1 AND expires_at>now()",
            &[&digest, &target],
        )
        .await;
    match lock {
        Ok(Some(_)) => {}
        Ok(None) => return Err(DENIED),
        Err(_) => return Err(DOWN),
    }
    let row = tx.query_opt(
        "SELECT f.writer,f.pending FROM sessions s LEFT JOIN archive_rekeys f ON f.account_id=coalesce($2,s.account_id)
         WHERE s.digest=$1 AND s.expires_at>now()
           AND ($2 IS NULL OR $2=s.account_id OR EXISTS(
             SELECT FROM account_members m JOIN archive_quota q ON q.id=m.owner_id
             WHERE m.owner_id=$2 AND m.member_id=s.account_id AND q.teams))", &[&digest,&target]).await;
    match row {
        Err(_) => return Err(DOWN),
        Ok(Some(row)) => {
            if row.get::<_, Option<bool>>(1) == Some(true) {
                return Err(StatusCode::LOCKED);
            }
            let Some(expected): Option<String> = row.get(0) else {
                return Ok(());
            };
            if !confirmed_reset && !bool::from(expected.as_bytes().ct_eq(supplied)) {
                return Err(StatusCode::PRECONDITION_FAILED);
            }
        }
        Ok(None) => return Err(DENIED),
    }
    Ok(())
}
