use super::*;
use ring::{aead, hkdf};
use rusqlite::OptionalExtension;

// Last successful scan, aggregate history and the last exposed entry IDs only.
type Record = (bool, Vec<(u64, usize, usize, usize, usize)>, Vec<String>);
#[derive(Default)]
pub(super) struct History {
    pub data: Record,
    pub error: bool,
}
impl History {
    pub fn due(&self, time: u64) -> bool {
        self.data.0
            && !self.error
            && self
                .data
                .1
                .first()
                .is_none_or(|x| time.saturating_sub(x.0) >= 86400)
    }
    pub fn record(&mut self, time: u64, checks: &[Check]) {
        let mut ids = vec![];
        for c in checks.iter().filter(|c| c.exposed) {
            ids.push(c.id.to_string());
        }
        let weak = checks.iter().filter(|c| c.weak).count();
        let reused = checks.iter().filter(|c| c.reused).count();
        self.data
            .1
            .insert(0, (time, checks.len(), ids.len(), weak, reused));
        self.data.1.truncate(30);
        self.data.2 = ids;
    }
}

pub(super) struct Store {
    slot: String,
    key: aead::LessSafeKey,
}
impl Store {
    pub fn new(subject: Uuid, secret: &str) -> Self {
        let salt = hkdf::Salt::new(hkdf::HKDF_SHA256, subject.as_bytes());
        let key = salt
            .extract(secret.as_bytes())
            .expand(&[b"papamo/pvault/local-health/v1"], &aead::AES_256_GCM)
            .expect("fixed AES key length")
            .into();
        Self {
            slot: subject.to_string(),
            key: aead::LessSafeKey::new(key),
        }
    }
    pub fn load(&self, db: &Connection) -> Result<History, ()> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS desktop_health(account TEXT PRIMARY KEY, sealed BLOB NOT NULL)").map_err(|_|())?;
        let bytes: Option<Vec<u8>> = db
            .query_row(
                "SELECT CASE WHEN length(sealed)<=8388608 THEN sealed END FROM desktop_health WHERE account=?1",
                [&self.slot],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| ())?;
        let Some(mut buf) = bytes else {
            return Ok(History::default());
        };
        let (nonce, body) = buf.split_at_mut_checked(12).ok_or(())?;
        let data = self
            .key
            .open_in_place(
                aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| ())?,
                aead::Aad::empty(),
                body,
            )
            .map_err(|_| ())?;
        Ok(History {
            data: serde_json::from_slice(data).map_err(|_| ())?,
            error: false,
        })
    }
    pub fn save(&self, db: &Connection, h: &History) -> Result<(), ()> {
        let mut iv = [0; 12];
        getrandom::fill(&mut iv).map_err(|_| ())?;
        let mut buf = serde_json::to_vec(&h.data).map_err(|_| ())?;
        self.key
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(iv),
                aead::Aad::empty(),
                &mut buf,
            )
            .map_err(|_| ())?;
        let sealed = [iv.as_slice(), &buf].concat();
        if sealed.len() > 8388608 {
            return Err(());
        }
        db.execute(
            "INSERT OR REPLACE INTO desktop_health(account,sealed) VALUES(?1,?2)",
            rusqlite::params![self.slot, sealed],
        )
        .map_err(|_| ())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn history_is_authenticated_isolated_bounded_and_opt_in() {
        let db = Connection::open_in_memory().unwrap();
        let id = Uuid::new_v4();
        let store = Store::new(id, "fixture");
        let mut h = store.load(&db).unwrap();
        assert!(!h.due(90000));
        h.data.0 = true;
        for i in 1..=31 {
            h.record(i, &[]);
        }
        store.save(&db, &h).unwrap();
        let h = store.load(&db).unwrap();
        assert!(h.data.1.len() == 30 && !h.due(86430) && h.due(86431));
        assert!(Store::new(id, "wrong").load(&db).is_err());
        assert!(
            !Store::new(Uuid::new_v4(), "fixture")
                .load(&db)
                .unwrap()
                .due(90000)
        );
        db.execute("UPDATE desktop_health SET sealed=zeroblob(14)", [])
            .unwrap();
        assert!(store.load(&db).is_err());
    }
}
