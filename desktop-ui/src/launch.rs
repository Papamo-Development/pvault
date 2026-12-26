//! Opening the window: the saved preferences and setup progress it starts from.
use super::*;

pub struct Startup {
    path: PathBuf,
    settings: bool,
    show_request: PathBuf,
    db: Connection,
    settings_path: PathBuf,
    external: bool,
    only_starred: bool,
    step: u8,
    completed: bool,
    baseline: i64,
    folder: Option<PathBuf>,
    reached: u8,
    /// The saved light or dark choice, or `None` to follow the system.
    dark: Option<bool>,
    data_version: i64,
    /// A papamo.dev inbox set up in Settings → Reply from anywhere is shown, already unlocked.
    hosted: Option<Arc<relay::Relay>>,
    code_rowid: i64,
}
pub fn suffixed(path: &std::path::Path, ext: &str) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(ext);
    PathBuf::from(s)
}
/// How this program was started without an archive to open: by the system at login (true) or by
/// its shortcut (false). `None` when the CLI named the archive.
pub fn opened_directly() -> Option<bool> {
    let at_login = std::env::args_os().nth(1).is_some_and(|a| a == login::ARG);
    let count = std::env::args_os().len();
    (count == 1 || (at_login && count == 2)).then_some(at_login)
}
/// Starts `psms desktop`, which prepares the archive and opens the window.
pub fn through_cli(at_login: bool) -> std::io::Result<()> {
    let path =
        std::env::current_exe()?.with_file_name(format!("psms{}", std::env::consts::EXE_SUFFIX));
    let mut cli = std::process::Command::new(path);
    if at_login {
        cli.env(login::ENV, "1");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cli.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cli.arg("desktop").spawn()?;
    Ok(())
}
/// Setup progress: the step, whether it finished, the message count it began with, and the
/// folder holding the phone's shortcut.
type Setup = (u8, bool, i64, Option<PathBuf>);
fn setup_progress(db: &Connection) -> rusqlite::Result<(Setup, u8)> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS desktop_setup(id INTEGER PRIMARY KEY,step INTEGER DEFAULT 0,completed INTEGER DEFAULT 0,baseline INTEGER DEFAULT 0,folder TEXT);INSERT OR IGNORE INTO desktop_setup(id,completed) SELECT 1,EXISTS(SELECT 1 FROM messages)")?;
    let setup = db.query_row(
        "SELECT step,completed,baseline,folder FROM desktop_setup WHERE id=1",
        [],
        |r| {
            Ok((
                r.get::<_, u8>(0)?,
                r.get::<_, bool>(1)?,
                r.get(2)?,
                r.get::<_, Option<String>>(3)?.map(PathBuf::from),
            ))
        },
    )?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS desktop_setup_progress(id INTEGER PRIMARY KEY CHECK(id=1),reached INTEGER NOT NULL);
        INSERT OR IGNORE INTO desktop_setup_progress SELECT id,max(step,CASE WHEN folder IS NULL THEN 0 ELSE 2 END) FROM desktop_setup;
        CREATE TRIGGER IF NOT EXISTS desktop_setup_reached AFTER UPDATE OF step ON desktop_setup BEGIN
        UPDATE desktop_setup_progress SET reached=max(reached,NEW.step) WHERE id=NEW.id; END;")?;
    let reached: u8 = db.query_row(
        "SELECT reached FROM desktop_setup_progress WHERE id=1",
        [],
        |r| r.get(0),
    )?;
    Ok((setup, reached))
}
fn saved_theme(db: &Connection) -> rusqlite::Result<Option<bool>> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS desktop_appearance(id INTEGER PRIMARY KEY CHECK(id=1),dark INTEGER NOT NULL)")?;
    db.query_row(
        "SELECT (SELECT dark FROM desktop_appearance WHERE id=1)",
        [],
        |r| r.get::<_, Option<bool>>(0),
    )
}
/// Only texts that arrive from now on are checked for one-time codes.
fn newest_rowid(db: &Connection, external: bool) -> rusqlite::Result<i64> {
    Ok(if external {
        0
    } else {
        db.query_row("SELECT coalesce(max(rowid),0) FROM messages", [], |r| {
            r.get(0)
        })?
    })
}
/// Hosted credentials last for this app session. Resume at the account choice if storage
/// selection was interrupted, including setups from older releases.
fn resumed_step(step: u8) -> u8 {
    if step == 1 { 0 } else { step }
}
fn shown_inbox(db: &Connection, allowed: bool) -> Option<Arc<relay::Relay>> {
    allowed.then(|| relay::hosted(db)).flatten().map(Arc::new)
}
fn starred_only(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row(
        "SELECT coalesce((SELECT starred_only FROM desktop_preferences WHERE id=1),0)",
        [],
        |r| r.get(0),
    )
}
fn prepare(db: &Connection, external: bool) -> rusqlite::Result<()> {
    db.execute_batch("PRAGMA foreign_keys=ON; CREATE TABLE IF NOT EXISTS desktop_preferences(id INTEGER PRIMARY KEY,starred_only INTEGER NOT NULL)")?;
    // The service creates this too; an older service may not have yet.
    if !external {
        db.execute_batch("CREATE TABLE IF NOT EXISTS message_reads(message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE, read_at INTEGER NOT NULL DEFAULT (unixepoch()))")?;
    }
    Ok(())
}
/// Whether an external database is selected, and the file that keeps this window's settings.
fn settings_file(path: &std::path::Path) -> std::io::Result<(bool, PathBuf)> {
    let external = suffixed(path, ".storage.json").try_exists()?;
    let settings_path = if external {
        suffixed(path, ".settings.sqlite3")
    } else {
        path.to_path_buf()
    };
    Ok((external, settings_path))
}
impl Startup {
    pub fn read(
        path: PathBuf,
        settings: bool,
        show_request: PathBuf,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let (external, settings_path) = settings_file(&path)?;
        let db = Connection::open_with_flags(&settings_path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        prepare(&db, external)?;
        let only_starred = starred_only(&db)?;
        let ((step, completed, baseline, folder), reached) = setup_progress(&db)?;
        let dark = saved_theme(&db)?;
        let data_version = db.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        let hosted = shown_inbox(&db, !external && !settings);
        let code_rowid = newest_rowid(&db, external)?;
        Ok(Self {
            path,
            settings,
            show_request,
            db,
            settings_path,
            external,
            only_starred,
            step: resumed_step(step),
            completed,
            baseline,
            folder,
            reached,
            dark,
            data_version,
            hosted,
            code_rowid,
        })
    }
    fn screen(&self) -> Screen {
        if self.settings {
            Screen::Settings
        } else if self.completed {
            Screen::Inbox
        } else {
            Screen::Setup
        }
    }
    pub fn run(self) {
        if !self.settings {
            relay::start(self.settings_path.clone());
        }
        gpui_kit::application()
            .with_assets(gpui_kit::assets::Assets)
            .run(move |cx| {
                gpui_kit::init(cx);
                if !self.settings {
                    otp::start();
                }
                cx.on_window_closed(|cx, _| {
                    if cx.windows().is_empty() {
                        cx.quit();
                    }
                })
                .detach();
                gpui_kit::open_window(window_options(cx), cx, |window, cx| {
                    let dark = apply_theme(self.dark, window, cx);
                    cx.new(|cx| dashboard(self, dark, window, cx))
                })
                .expect("could not create the native pVault window");
                cx.activate(true);
            });
    }
}
fn window_options(cx: &App) -> WindowOptions {
    let preferred = size(px(900.), px(620.));
    let size = cx
        .primary_display()
        .map(|display| {
            let available = display.visible_bounds().size;
            size(
                preferred.width.min(available.width * 0.90),
                preferred.height.min(available.height * 0.90),
            )
        })
        .unwrap_or(preferred);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size, cx))),
        titlebar: Some(TitlebarOptions {
            title: Some("pVault".into()),
            ..Default::default()
        }),
        ..Default::default()
    }
}
fn apply_theme(preference: Option<bool>, window: &mut Window, cx: &mut App) -> bool {
    let dark = preference.unwrap_or_else(|| ThemeMode::from(window.appearance()).is_dark());
    Theme::change(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        Some(window),
        cx,
    );
    dark
}
fn input(
    placeholder: &'static str,
    masked: bool,
    window: &mut Window,
    cx: &mut Context<Dashboard>,
) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .masked(masked)
    })
}
fn dashboard(
    startup: Startup,
    dark: bool,
    window: &mut Window,
    cx: &mut Context<Dashboard>,
) -> Dashboard {
    let endpoint = input("archive.example.com", false, window, cx);
    let form = connect::Form::new(&startup.db, &endpoint, window, cx);
    let show_request = startup.show_request.clone();
    let screen = startup.screen();
    let landing = opening::Landing::default();
    let still = startup.settings || login::launched_at_login();
    let s = Dashboard {
        vault: Default::default(),
        form,
        update: None,
        updating: false,
        checking: false,
        auto_update: login::launched_at_login(),
        update_status: "Waiting to check.".into(),
        checked_at: None,
        storage_engine: None,
        storage_file: input("Path to private connection file", false, window, cx),
        migrating: false,
        db: startup.db,
        external: startup.external,
        external_page: None,
        external_newest: 0,
        path: startup.path,
        screen,
        dark,
        starred: startup.only_starred,
        page: 0,
        older: false,
        threads: Vec::new(),
        selected: None,
        search: input("Search this page", false, window, cx),
        key: input("Recovery words", true, window, cx),
        endpoint,
        hook_url: input("Receiver URL", false, window, cx),
        hook_token: input("", true, window, cx),
        delivery_url: input("https://example.com/webhook", false, window, cx),
        relay_words: input("Your recovery words", true, window, cx),
        relay_url: input("https://your-tunnel.example.com/v1", false, window, cx),
        relay_token: input("Owner or API token", true, window, cx),
        relay_kit: None,
        relay_busy: false,
        code_rowid: startup.code_rowid,
        session_key: None,
        hosted: startup.hosted,
        hosted_cards: Default::default(),
        hosted_chats: Default::default(),
        hosted_seen: None,
        pending_hosted: None,
        upsell_closed: false,
        upsell_never: false,
        reading_scroll: ScrollHandle::new(),
        settings_search: input("Search settings", false, window, cx),
        settings_path: startup.settings_path,
        contacts_done: Default::default(),
        alert_seen: Default::default(),
        messages_error: None,
        contacts_error: None,
        phone_health: None,
        autofill_asked: Default::default(),
        health_closed: false,
        photos: Default::default(),
        alert_source: None,
        contacts_full_at: None,
        reading_shown: Default::default(),
        expiry: Some(30),
        unlock_box: false,
        notice: String::new(),
        reached: startup.reached,
        step: startup.step,
        folder: startup.folder,
        baseline: startup.baseline,
        logo: Arc::new(Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../../assets/psms-mark.png").to_vec(),
        )),
        opening: cx.new(|_| opening::Opening::new(landing.clone(), still)),
        landing,
        data_version: startup.data_version,
        cards: Default::default(),
        card_open: false,
        card_editing: false,
        card_fields: ["Name", "Company", "Job title", "Notes"]
            .map(|hint| input(hint, false, window, cx)),
        phone_rows: Vec::new(),
        email_rows: Vec::new(),
        card_photo: None,
        reply: input("Message", false, window, cx),
        composing: false,
        later_open: false,
        new_to: input("Phone number or email", false, window, cx),
        sending: false,
    };
    begin(s, show_request, window, cx)
}
/// Starts what the window keeps checking, then opens the vault screen.
fn begin(
    mut s: Dashboard,
    show_request: PathBuf,
    window: &mut Window,
    cx: &mut Context<Dashboard>,
) -> Dashboard {
    // Inputs only redraw when their owner does, so re-render on every edit.
    for field in [&s.search, &s.reply, &s.settings_search]
        .into_iter()
        .chain(s.card_fields.iter())
        .cloned()
        .collect::<Vec<_>>()
    {
        cx.subscribe(
            &field,
            |_, _, event: &gpui_kit::component::input::InputEvent, cx| {
                if matches!(event, gpui_kit::component::input::InputEvent::Change) {
                    cx.notify()
                }
            },
        )
        .detach();
    }
    watch::start(show_request, window, cx);
    if s.screen == Screen::Setup && s.step == 1 {
        s.detect_domain(window, cx);
    }
    s.start_vault(window, cx);
    s
}
