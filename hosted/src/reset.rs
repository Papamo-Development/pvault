//! Deletes a vault whose recovery key is lost. The Papamo site asks for a link once the owner is
//! signed in and emails it to the account's address; whoever opens that link confirms. Both calls
//! need the site's own key, so a signed-in app can never get the link without the email.
use super::*;

const LINK_MINUTES: i32 = 60;

fn site(app: &App, h: &HeaderMap) -> Result<(), Failure> {
    let expected = Sha256::digest(app.exchange_key.as_bytes());
    if bool::from(bearer(h)?.as_slice().ct_eq(expected.as_slice())) {
        Ok(())
    } else {
        Err(DENIED)
    }
}

#[derive(Deserialize)]
pub(super) struct Request {
    subject: Uuid,
}
/// A new link replaces the last one. One a minute per account, so nobody's inbox can be flooded.
pub(super) async fn request(
    State(app): State<App>,
    h: HeaderMap,
    Json(body): Json<Request>,
) -> Reply {
    site(&app, &h)?;
    let db = app.pool.get().await.map_err(|_| DOWN)?;
    let (token, digest) = new_token();
    db.query_opt(
        "INSERT INTO vault_resets(account_id,digest,requested_at,expires_at)
           SELECT id,$2,now(),now()+make_interval(mins=>$3) FROM accounts WHERE sg_subject=$1
         ON CONFLICT(account_id) DO UPDATE SET digest=excluded.digest,
           requested_at=excluded.requested_at, expires_at=excluded.expires_at
           WHERE vault_resets.requested_at <= now()-interval '1 minute'
         RETURNING 1",
        &[&body.subject.to_string(), &digest, &LINK_MINUTES],
    )
    .await
    .map_err(|_| DOWN)?
    .ok_or(StatusCode::TOO_MANY_REQUESTS)?;
    Ok(Json(json!({ "token": token })))
}

#[derive(Deserialize)]
pub(super) struct Confirm {
    token: String,
    /// Only names the account, so the site can clear the receiver first and the link still works
    /// if that fails.
    #[serde(default)]
    check: bool,
}
pub(super) async fn confirm(
    State(app): State<App>,
    h: HeaderMap,
    Json(body): Json<Confirm>,
) -> Reply {
    site(&app, &h)?;
    let mut db = app.pool.get().await.map_err(|_| DOWN)?;
    let tx = rekey::write_transaction(&mut db).await?;
    let (user, subject) = open_link(&tx, &body.token).await?;
    lock_vault(&tx, user).await?;
    if !body.check {
        delete_vault(&tx, user).await?;
        tx.commit().await.map_err(|_| DOWN)?;
    }
    Ok(Json(json!({ "subject": subject })))
}

type Tx<'a> = deadpool_postgres::Transaction<'a>;

/// The account a live link belongs to, holding the link so it can't be used twice at once.
async fn open_link(tx: &Tx<'_>, token: &str) -> Result<(i64, String), Failure> {
    let digest = Sha256::digest(token.as_bytes()).to_vec();
    let row = tx
        .query_opt(
            "SELECT r.account_id,a.sg_subject FROM vault_resets r JOIN accounts a ON a.id=r.account_id
             WHERE r.digest=$1 AND r.expires_at>now() FOR UPDATE OF r",
            &[&digest],
        )
        .await
        .map_err(|_| DOWN)?
        .ok_or(StatusCode::GONE)?;
    Ok((row.get(0), row.get(1)))
}

/// Writes hold this lock shared: wait for those in flight, so nothing sealed with the old key
/// lands afterwards. Kit migrations take it too, and an unfinished one refuses the reset.
async fn lock_vault(tx: &Tx<'_>, user: i64) -> Result<(), Failure> {
    tx.execute(
        "SELECT pg_advisory_xact_lock($1 # 726195442::bigint)",
        &[&user],
    )
    .await
    .map_err(|_| DOWN)?;
    let pending: bool = tx
        .query_one(
            "SELECT EXISTS(SELECT FROM archive_rekeys WHERE account_id=$1 AND pending)",
            &[&user],
        )
        .await
        .map_err(|_| DOWN)?
        .get(0);
    if pending {
        return Err(StatusCode::LOCKED);
    }
    Ok(())
}

async fn delete_vault(tx: &Tx<'_>, user: i64) -> Result<(), Failure> {
    erase_archive(tx, user).await?;
    for sql in [
        "DELETE FROM password_vault_backups WHERE account_id=$1",
        // Signed-in apps still hold the old key.
        "DELETE FROM sessions WHERE account_id=$1 AND scope='owner'",
        "DELETE FROM vault_resets WHERE account_id=$1",
    ] {
        tx.execute(sql, &[&user]).await.map_err(|_| DOWN)?;
    }
    Ok(())
}
