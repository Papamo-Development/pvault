use super::*;
use ring::{aead, hkdf, hmac};

pub(super) struct Cache {
    key: aead::LessSafeKey,
    index: hmac::Key,
}
impl Cache {
    pub fn new(v: &OpenVault) -> Option<Self> {
        match &v.source {
            Source::Papamo(c) => Self::derive(c.session.subject, c.session.inbox.key().as_bytes()),
            Source::Local { credentials, .. } => {
                let key = credentials.transform_key(&v.file.kdf, None).ok()?;
                Self::derive(v.file.database.root().uuid(), &key)
            }
        }
    }
    fn derive(id: Uuid, secret: &[u8]) -> Option<Self> {
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, id.as_bytes()).extract(secret);
        let key = prk
            .expand(&[b"pvault/icons/data/v1"], &aead::AES_256_GCM)
            .ok()?
            .into();
        let index = prk
            .expand(&[b"pvault/icons/host/v1"], hmac::HMAC_SHA256)
            .ok()?
            .into();
        Some(Self {
            key: aead::LessSafeKey::new(key),
            index,
        })
    }
    pub fn setup(db: &Connection) -> rusqlite::Result<()> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS desktop_icons (slot BLOB PRIMARY KEY,expires INTEGER NOT NULL,data BLOB NOT NULL)")?;
        db.execute(
            "DELETE FROM desktop_icons WHERE expires<=?1",
            [now() as i64],
        )?;
        Ok(())
    }
    pub fn lookup(&self, db: &Connection, host: &str) -> Option<Option<Picture>> {
        let (data, _) = self.read(db, host)?;
        if data.is_empty() {
            Some(None)
        } else {
            picture(&data).map(Some)
        }
    }

    fn read(&self, db: &Connection, host: &str) -> Option<(Vec<u8>, i64)> {
        let slot = hmac::sign(&self.index, host.as_bytes());
        let (mut blob,expires):(Vec<u8>,i64)=db.query_row(
            "SELECT data,expires FROM desktop_icons WHERE slot=?1 AND expires>?2 AND length(data)<=65536",
            rusqlite::params![slot.as_ref(),now() as i64],|row|Ok((row.get(0)?,row.get(1)?))
        ).ok()?;
        let (iv, body) = blob.split_at_mut_checked(12)?;
        let data = self
            .key
            .open_in_place(
                aead::Nonce::try_assume_unique_for_key(iv).ok()?,
                aead::Aad::from(slot.as_ref()),
                body,
            )
            .ok()?;
        Some((data.to_vec(), expires))
    }

    pub fn transfer(&self, db: &Connection, host: &str, next: &Self) {
        if let Some((data, expires)) = self.read(db, host) {
            next.seal(db, host, data, expires);
        }
    }

    pub fn write(&self, db: &Connection, host: &str, icon: Option<&Picture>) -> Option<()> {
        let data = icon.map(|img| img.bytes.clone()).unwrap_or_default();
        let ttl = if icon.is_some() { 30 * 86400 } else { 86400 };
        self.seal(db, host, data, now() as i64 + ttl)
    }

    fn seal(&self, db: &Connection, host: &str, mut data: Vec<u8>, expires: i64) -> Option<()> {
        let slot = hmac::sign(&self.index, host.as_bytes());
        let mut iv = [0; 12];
        getrandom::fill(&mut iv).ok()?;
        self.key
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(iv),
                aead::Aad::from(slot.as_ref()),
                &mut data,
            )
            .ok()?;
        let sealed = [iv.as_slice(), &data].concat();
        db.execute(
            "INSERT OR REPLACE INTO desktop_icons(slot,expires,data) VALUES(?1,?2,?3)",
            rusqlite::params![slot.as_ref(), expires, sealed],
        )
        .ok()?;
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Cache, Connection, Uuid, picture};
    use std::io::Cursor;
    #[test]
    fn cached_icons_and_misses_are_private_scoped_and_expire() {
        let db = Connection::open_in_memory().unwrap();
        Cache::setup(&db).unwrap();
        let id = Uuid::new_v4();
        let cache = Cache::derive(id, b"fixture").unwrap();
        let mut data = Cursor::new(vec![]);
        image::DynamicImage::new_rgba8(16, 16)
            .write_to(&mut data, image::ImageFormat::Png)
            .unwrap();
        let icon = picture(data.get_ref()).unwrap();
        cache.write(&db, "site.example", Some(&icon)).unwrap();
        cache.write(&db, "missing.example", None).unwrap();
        let rotated = Cache::derive(id, b"rotated").unwrap();
        cache.transfer(&db, "site.example", &rotated);
        cache.transfer(&db, "missing.example", &rotated);
        assert!(matches!(rotated.lookup(&db, "site.example"), Some(Some(_))));
        assert!(matches!(rotated.lookup(&db, "missing.example"), Some(None)));
        let reopened = Cache::derive(id, b"fixture").unwrap();
        assert!(matches!(
            reopened.lookup(&db, "site.example"),
            Some(Some(_))
        ));
        assert!(matches!(
            reopened.lookup(&db, "missing.example"),
            Some(None)
        ));
        assert!(
            Cache::derive(Uuid::new_v4(), b"fixture")
                .unwrap()
                .lookup(&db, "site.example")
                .is_none()
        );
        db.execute("UPDATE desktop_icons SET data=zeroblob(40) WHERE expires=(SELECT MAX(expires) FROM desktop_icons)",[]).unwrap();
        assert!(reopened.lookup(&db, "site.example").is_none());
        db.execute("UPDATE desktop_icons SET expires=0", [])
            .unwrap();
        assert!(reopened.lookup(&db, "missing.example").is_none());
    }
}
