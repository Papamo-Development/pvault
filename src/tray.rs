use std::{
    error::Error,
    fs::File,
    path::{Path, PathBuf},
    process::Child,
    sync::{Arc, Mutex, mpsc},
    thread,
};
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem},
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PostThreadMessageW, TranslateMessage, WM_QUIT,
};

pub struct Tray {
    tid: u32,
    thread: Option<thread::JoinHandle<()>>,
}
impl Drop for Tray {
    fn drop(&mut self) {
        // The message queue belongs to our tray thread and has been created by the tray window.
        unsafe {
            PostThreadMessageW(self.tid, WM_QUIT, 0, 0);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
type Windows = Arc<Mutex<Vec<Child>>>;

/// The icon, with its menu items, which live as long as the tray does.
fn icon() -> Result<(TrayIcon, [MenuItem; 3]), Box<dyn Error>> {
    let menu = Menu::new();
    let open = MenuItem::with_id("open", "Open", true, None);
    let settings = MenuItem::with_id("settings", "Settings", true, None);
    let exit = MenuItem::with_id("exit", "Exit", true, None);
    menu.append_items(&[&open, &settings, &exit])?;
    let icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("pVault")
        .with_icon(Icon::from_resource(1, Some((32, 32)))?)
        .build()?;
    Ok((icon, [open, settings, exit]))
}
fn choose(event: &MenuEvent, db: &Path, stop: &Path, windows: &Windows) {
    if event.id == "exit" {
        if let Err(e) = File::create(stop) {
            eprintln!("Could not stop pVault: {e}");
        }
        return;
    }
    match crate::native::launch(db, event.id == "settings") {
        Ok(child) => {
            if let Ok(mut list) = windows.lock() {
                list.retain_mut(|c| matches!(c.try_wait(), Ok(None)));
                list.push(child);
            }
        }
        Err(e) => eprintln!("{e}"),
    }
}
/// The Windows notification area dispatches menu input through this thread's message loop.
fn dispatch_messages(ready: &mpsc::SyncSender<Result<u32, String>>) {
    unsafe {
        let _ = ready.send(Ok(GetCurrentThreadId()));
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
fn close(windows: &Windows) {
    if let Ok(mut list) = windows.lock() {
        for child in list.iter_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
pub fn start(db: &Path, stop: PathBuf) -> Result<Tray, Box<dyn Error>> {
    let db = db.to_owned();
    let (tx, rx) = mpsc::sync_channel(1);
    let handle = thread::spawn(move || {
        let _icon = match icon() {
            Ok(icon) => icon,
            Err(e) => {
                let _ = tx.send(Err(e.to_string()));
                return;
            }
        };
        let children = Windows::default();
        let windows = children.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            choose(&event, &db, &stop, &windows)
        })));
        dispatch_messages(&tx);
        MenuEvent::set_event_handler(None);
        close(&children);
    });
    Ok(Tray {
        tid: rx.recv()??,
        thread: Some(handle),
    })
}
