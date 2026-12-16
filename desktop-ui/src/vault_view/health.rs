use super::*;
use history::{History, Store};
use std::collections::{HashMap, HashSet};
use tokio::sync::oneshot;
mod history;
mod range;
mod view;

struct Check {
    id: Uuid,
    row: usize,
    reused: bool,
    weak: bool,
    exposed: bool,
    fresh: bool,
}
#[derive(Default)]
pub(super) struct Report {
    filter: view::Filter,
    explain: bool,
    checks: Vec<Check>,
    history: History,
    store: Option<Store>,
    cancel: Option<oneshot::Sender<()>>,
    generation: Arc<()>,
    checked: bool,
    failed: bool,
}

fn passwords<'a>(group: &'a Group, bin: Option<Uuid>, visit: &mut impl FnMut(Uuid, &'a str)) {
    for entry in group.entries() {
        let password = entry.password().expose_secret();
        if !password.is_empty() {
            visit(entry.uuid(), password);
        }
    }
    for child in group.groups().iter().filter(|g| Some(g.uuid()) != bin) {
        passwords(child, bin, visit);
    }
}

impl OpenVault {
    pub(super) fn prepare_health(&mut self, db: &Connection) {
        let mut report = Report::default();
        if let Some(c) = self.cloud().filter(|c| c.plus) {
            let store = Store::new(c.session.subject, c.session.inbox.key());
            match store.load(db) {
                Ok(h) => report.history = h,
                Err(()) => report.history.error = true,
            }
            report.store = Some(store);
        }
        self.report = report;
    }
    fn collect_checks(&self, mut batch: Option<&mut range::Batch>) -> Vec<Check> {
        let rows: HashMap<_, _> = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id, i))
            .collect();
        let mut seen = HashMap::new();
        let mut checks: Vec<Check> = vec![];
        let db = &self.file.database;
        passwords(db.root(), db.meta().recycle_bin(), &mut |id, password| {
            let Some(&row) = rows.get(&id) else {
                return;
            };
            if !self.visible(row, false) {
                return;
            }
            if let Some(b) = batch.as_deref_mut() {
                b.add(id, password);
            }
            let previous = seen.insert(password, checks.len());
            if let Some(i) = previous {
                checks[i].reused = true;
            }
            checks.push(Check {
                id,
                row,
                reused: previous.is_some(),
                weak: weak(password),
                exposed: false,
                fresh: false,
            });
        });
        checks
    }
}

pub(super) fn weak(password: &str) -> bool {
    password.chars().count() < 15 || zxcvbn::zxcvbn(password, &[]).score() < zxcvbn::Score::Three
}

impl Report {
    fn toggle_daily(&mut self, db: &Connection) {
        self.history.data.0 = !self.history.data.0;
        if !self.history.data.0 {
            self.cancel.take();
            self.generation = Arc::new(());
        }
        self.save(db);
        self.failed = false;
    }
    fn save(&mut self, db: &Connection) {
        if let Some(store) = &self.store {
            self.history.error = store.save(db, &self.history).is_err();
        }
    }
    fn finish(&mut self, result: Result<Vec<Uuid>, ()>, db: &Connection) {
        self.cancel = None;
        let Ok(ids) = result else {
            self.failed = true;
            return;
        };
        self.failed = false;
        let hits: HashSet<_> = ids.into_iter().collect();
        let old: HashSet<_> = self
            .history
            .data
            .2
            .iter()
            .filter_map(|s| Uuid::parse_str(s).ok())
            .collect();
        for c in &mut self.checks {
            c.exposed = hits.contains(&c.id);
            c.fresh = c.exposed && !self.history.data.1.is_empty() && !old.contains(&c.id);
        }
        self.checked = true;
        if self.store.is_some() && !self.history.error {
            self.history.record(now(), &self.checks);
            self.save(db);
        }
    }
    fn due(&self) -> bool {
        self.store.is_some() && self.cancel.is_none() && !self.failed && self.history.due(now())
    }
}

impl Dashboard {
    pub(super) fn show_health(&self) -> bool {
        self.vault.health_open && self.screen == Screen::Passwords
    }
    pub(super) fn poll_health(&mut self, cx: &mut Context<Self>) {
        if self
            .vault
            .opened
            .as_ref()
            .is_some_and(|v| v.report.due() && !v.rows.is_empty())
        {
            self.scan_passwords(cx);
        }
    }
    fn scan_passwords(&mut self, cx: &mut Context<Self>) {
        let Some(v) = self.vault.opened.as_mut() else {
            return;
        };
        if v.report.cancel.is_some() {
            return;
        }
        let mut batch = range::Batch::default();
        let checks = v.collect_checks(Some(&mut batch));
        if checks.is_empty() {
            v.report.failed = true;
            return;
        }
        let report = &mut v.report;
        report.checks = checks;
        report.failed = false;
        report.checked = false;
        let (tx, rx) = oneshot::channel();
        report.cancel = Some(tx);
        let generation = report.generation.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { run_scan(batch, rx) })
                .await;
            let _ = this.update(cx, |s, cx| {
                let Some(v) = s.vault.opened.as_mut() else {
                    return;
                };
                if !Arc::ptr_eq(&generation, &v.report.generation) {
                    return;
                }
                v.report.finish(result, &s.db);
                cx.notify();
            });
        })
        .detach();
    }
}

fn run_scan(batch: range::Batch, mut rx: oneshot::Receiver<()>) -> Result<Vec<Uuid>, ()> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| ())?;
    rt.block_on(async {
        tokio::select! {
            biased;
            _=&mut rx=>Err(()),
            r=batch.scan()=>r,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn local_checks_skip_deleted_and_passwordless_entries() {
        let mut db = Database::new("Example".into());
        let mut trash = Group::new("Trash".into());
        db.meta_mut().set_recycle_bin(Some(trash.uuid()));
        let mut entry = Entry::new("Deleted".into());
        entry.set_password("discard".to_owned().into());
        trash.entries_mut().push(entry);
        db.root_mut().groups_mut().push(trash);
        for pw in ["", "abc", "abc", "example-long-phrase"] {
            let mut entry = Entry::new("Login".into());
            entry.set_password(pw.to_owned().into());
            db.root_mut().entries_mut().push(entry);
        }
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("local.kdbx");
        let credentials = Credentials::password(Uuid::new_v4().to_string());
        pvault_store::save_new(KdbxFile::new(db), &credentials, &path).unwrap();
        let v = OpenVault::load(path, credentials).unwrap();
        let checks = v.collect_checks(None);
        assert!(checks.len() == 3 && checks[0].weak && checks[0].reused && checks[1].reused);
        assert!(!checks[2].weak && !checks[2].reused && !v.report.due());
    }

    #[::core::prelude::v1::test]
    fn dropped_session_cancels_batch_before_network() {
        let (tx, rx) = oneshot::channel();
        let report = Report {
            cancel: Some(tx),
            ..Default::default()
        };
        let generation = report.generation.clone();
        drop(report);
        assert!(run_scan(range::Batch::default(), rx).is_err());
        assert!(!Arc::ptr_eq(&generation, &Report::default().generation));
    }

    #[::core::prelude::v1::test]
    fn disabling_checks_invalidates_pending_results() {
        let db = Connection::open_in_memory().unwrap();
        let (tx, mut rx) = oneshot::channel();
        let mut r = Report {
            cancel: Some(tx),
            ..Default::default()
        };
        r.history.data.0 = true;
        let generation = r.generation.clone();
        r.toggle_daily(&db);
        assert!(!Arc::ptr_eq(&generation, &r.generation));
        assert!(matches!(
            rx.try_recv(),
            Err(oneshot::error::TryRecvError::Closed)
        ));
        assert!(!r.history.data.0);
    }

    #[::core::prelude::v1::test]
    fn alert_only_on_transition_and_failed_checks_preserve_history() {
        let db = Connection::open_in_memory().unwrap();
        let store = Store::new(Uuid::new_v4(), "fixture");
        let history = store.load(&db).unwrap();
        let id = Uuid::new_v4();
        let mut r = Report {
            store: Some(store),
            history,
            checks: vec![Check {
                id,
                row: 0,
                weak: false,
                reused: false,
                exposed: false,
                fresh: false,
            }],
            ..Default::default()
        };
        r.finish(Ok(vec![]), &db);
        r.finish(Err(()), &db);
        assert!(r.failed && r.history.data.1.len() == 1);
        r.finish(Ok(vec![id]), &db);
        assert!(r.checks[0].fresh && r.checks[0].exposed);
        r.finish(Ok(vec![id]), &db);
        assert!(!r.checks[0].fresh && r.checks[0].exposed);
    }

    #[::core::prelude::v1::test]
    #[ignore = "opt-in public HIBP check using a fixed synthetic value"]
    fn public_range_smoke() {
        let (_tx, rx) = oneshot::channel();
        let id = Uuid::new_v4();
        let mut batch = range::Batch::default();
        batch.add(id, "abc");
        assert!(run_scan(batch, rx).is_ok_and(|hits| hits == [id]));
    }
}
