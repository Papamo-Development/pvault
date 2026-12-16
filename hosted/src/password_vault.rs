use super::*;
use axum::{
    body::Bytes,
    http::header,
    response::{IntoResponse, Response},
};

use pvault_wire as wire;

// Vault backups are personal. Team/inbox selectors and non-owner sessions
// cannot grant access to another person's vault.
pub(super) async fn owner(app: &App, headers: &HeaderMap) -> Result<(i64, String), Failure> {
    if headers.contains_key("x-psms-inbox") {
        return Err(StatusCode::FORBIDDEN);
    }
    let row = app
        .pool
        .get()
        .await
        .map_err(|_| DOWN)?
        .query_opt(
            "SELECT a.id,a.sg_subject FROM accounts a JOIN sessions s ON s.account_id=a.id
         WHERE s.digest=$1 AND s.scope='owner' AND s.expires_at>now() AND a.sg_subject IS NOT NULL",
            &[&bearer(headers)?],
        )
        .await
        .map_err(|_| DOWN)?
        .ok_or(DENIED)?;
    Ok((row.get(0), row.get(1)))
}
pub(super) async fn get_backup(
    State(app): State<App>,
    headers: HeaderMap,
) -> Result<Response, Failure> {
    let (id, subject) = owner(&app, &headers).await?;
    let known = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|header| header.to_str().ok())
        .and_then(|tag| tag.strip_prefix('"'))
        .and_then(|tag| tag.strip_suffix('"'))
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(-1);
    let row = app.pool.get().await.map_err(|_| DOWN)?.query_opt(
        "SELECT revision, CASE WHEN revision=$2 THEN NULL ELSE envelope END FROM password_vault_backups WHERE account_id=$1",
        &[&id,&known],
    ).await.map_err(|_|DOWN)?;
    let (revision, bytes) = match row {
        Some(row) => (
            row.get::<_, i64>(0),
            row.get::<_, Option<Vec<u8>>>(1).unwrap_or_default(),
        ),
        None => (0, Vec::new()),
    };
    let status = if revision == known {
        StatusCode::NOT_MODIFIED
    } else if revision == 0 {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::OK
    };
    let tag = format!("\"{revision}\"");
    Ok((
        status,
        [
            (header::CACHE_CONTROL.as_str(), "no-store"),
            ("x-pvault-subject", &subject),
            (header::ETAG.as_str(), &tag),
            (header::CONTENT_TYPE.as_str(), "application/octet-stream"),
        ],
        bytes,
    )
        .into_response())
}
pub(super) async fn put_backup(
    State(app): State<App>,
    headers: HeaderMap,
    request: axum::extract::Request,
) -> Result<StatusCode, Failure> {
    let (id, subject) = owner(&app, &headers).await?;
    if headers
        .get("x-pvault-subject")
        .and_then(|v| v.to_str().ok())
        != Some(&subject)
    {
        return Err(StatusCode::CONFLICT);
    }
    let body: Bytes = axum::body::to_bytes(request.into_body(), wire::LIMIT)
        .await
        .map_err(|_| StatusCode::PAYLOAD_TOO_LARGE)?;
    let rev = wire::revision(&body).ok_or(StatusCode::BAD_REQUEST)?;
    let db = app.pool.get().await.map_err(|_| DOWN)?;
    let written = if rev == 1 {
        db.execute("INSERT INTO password_vault_backups(account_id,revision,envelope) VALUES($1,$2,$3) ON CONFLICT DO NOTHING",
            &[&id,&rev,&&body[..]]).await
    } else {
        db.execute("UPDATE password_vault_backups SET revision=$2,envelope=$3 WHERE account_id=$1 AND revision=$4",
            &[&id,&rev,&&body[..],&(rev-1)]).await
    }.map_err(|_| DOWN)?;
    if written == 1 {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(StatusCode::CONFLICT)
    }
}
