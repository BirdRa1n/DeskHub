//! Tray icon and the Win32 message loop it needs. The loop sleeps until a message arrives.

use std::cell::RefCell;
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::ptr::null_mut;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use hub_core::{branding::APP_NAME, say};
use hub_ipc::window;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM};
use windows_sys::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, NIF_INFO, NIIF_INFO, NIIF_RESPECT_QUIET_TIME, NIIF_WARNING, NIM_MODIFY,
    NIN_BALLOONUSERCLICK, NOTIFYICONDATAW, SetWindowSubclass, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, DispatchMessageW, GetMessageW, MSG, PBT_APMRESUMEAUTOMATIC,
    PM_NOREMOVE, PeekMessageW, PostThreadMessageW, TranslateMessage, WM_APP, WM_POWERBROADCAST,
    WM_QUIT, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};

use crate::autostart;
use crate::clicks::Clicks;

/// Message to this thread, see `Handle::open_window`.
const OPEN_WINDOW: u32 = WM_APP;
/// The start with Windows was changed elsewhere, so the menu has to follow.
const SHOW_STARTUP: u32 = WM_APP + 1;
/// The language was changed.
const TRANSLATE_MENU: u32 = WM_APP + 2;

#[derive(Clone)]
pub struct Handle(u32);

impl Handle {
    pub fn for_this_thread() -> Self {
        // SAFETY: plain Win32 calls with a valid MSG. PeekMessage creates this thread's queue, so
        // a quit posted before the loop starts is not lost.
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
            Self(GetCurrentThreadId())
        }
    }

    pub fn quit(&self) {
        // SAFETY: posting to a thread id has no memory requirements.
        unsafe { PostThreadMessageW(self.0, WM_QUIT, 0, 0) };
    }

    pub fn open_window(&self) {
        // SAFETY: as above.
        unsafe { PostThreadMessageW(self.0, OPEN_WINDOW, 0, 0) };
    }

    pub fn translate_menu(&self) {
        // SAFETY: as above.
        unsafe { PostThreadMessageW(self.0, TRANSLATE_MENU, 0, 0) };
    }

    pub fn set_startup(&self, on: bool) -> Result<(), String> {
        let result = autostart::set(on);
        // SAFETY: as above.
        unsafe { PostThreadMessageW(self.0, SHOW_STARTUP, 0, 0) };
        result.map_err(|error| {
            say!([
                "Windows did not allow it: {error}",
                "O Windows não permitiu: {error}",
                "Windows no lo permitió: {error}",
                "Windows hat es nicht erlaubt: {error}"
            ])
        })
    }
}

/// `None` where it cannot be changed.
pub fn startup() -> Option<bool> {
    Some(autostart::is_on())
}

/// Lets the running agent bring its window to the front. Windows allows that only to the
/// program that the user is dealing with, which is this one when it was just started.
pub fn let_others_raise() {
    // SAFETY: takes no pointers.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

/// Holds the process now, so its id cannot come to mean another one. The answer waits for its
/// end and tells whether it came in time.
pub fn watch_end(pid: u32) -> impl FnOnce(Duration) -> bool {
    // SAFETY: takes no pointers. The handle is closed below.
    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    move |time| {
        if process.is_null() {
            return false;
        }
        // SAFETY: `process` is an open handle, closed once.
        unsafe {
            let result = WaitForSingleObject(process, time.as_millis() as u32);
            CloseHandle(process);
            result == WAIT_OBJECT_0
        }
    }
}

thread_local! {
    static STARTUP: RefCell<Option<CheckMenuItem>> = const { RefCell::new(None) };
    /// To open and to quit.
    static ENTRIES: RefCell<Option<[MenuItem; 2]>> = const { RefCell::new(None) };
}

fn translate_menu() {
    let [open, startup, quit] = menu_texts();
    STARTUP.with_borrow(|item| item.iter().for_each(|item| item.set_text(startup)));
    ENTRIES.with_borrow(|entries| {
        if let Some(entries) = entries {
            entries[0].set_text(open);
            entries[1].set_text(quit);
        }
    });
}

static UI: Mutex<Option<Child>> = Mutex::new(None);

fn is_running(ui: &mut Option<Child>) -> bool {
    ui.as_mut().is_some_and(|child| matches!(child.try_wait(), Ok(None)))
}

/// Can be called from any thread.
pub fn window_open() -> bool {
    is_running(&mut UI.lock().unwrap())
}

enum Notifier {
    /// Notifications that arrived before the tray icon existed.
    Waiting(Vec<(String, String, bool)>),
    /// Window of the tray icon. An address, because window handles are not `Send`.
    Ready(usize),
}

static NOTIFIER: Mutex<Notifier> = Mutex::new(Notifier::Waiting(Vec::new()));

/// Shows a Windows notification. Can be called from any thread.
pub fn notify(title: &str, text: &str, warning: bool) {
    let window = match &mut *NOTIFIER.lock().unwrap() {
        Notifier::Waiting(list) => return list.push((title.into(), text.into(), warning)),
        Notifier::Ready(window) => *window as HWND,
    };
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uFlags: NIF_INFO,
        dwInfoFlags: if warning { NIIF_WARNING } else { NIIF_INFO } | NIIF_RESPECT_QUIET_TIME,
        ..Default::default()
    };
    copy_text(&mut data.szInfoTitle, title);
    copy_text(&mut data.szInfo, text);
    // tray-icon numbers its icons from 1 without telling which one; others are refused.
    let shown = (1..=4).any(|id| {
        data.uID = id;
        // SAFETY: `data` is initialized and outlives the call.
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) != 0 }
    });
    if !shown {
        eprintln!("cannot show the notification: {title}");
    }
}

static ON_LOCK: OnceLock<Box<dyn Fn(bool) + Send + Sync>> = OnceLock::new();

/// Tells when the screen is locked (`true`) and unlocked.
pub fn watch_lock(notify: impl Fn(bool) + Send + Sync + 'static) {
    let _ = ON_LOCK.set(Box::new(notify));
}

static ON_RESUME: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Tells when the computer is back from sleep.
pub fn watch_sleep(notify: impl Fn() + Send + Sync + 'static) {
    let _ = ON_RESUME.set(Box::new(notify));
}

static WANTS_PANEL: OnceLock<Box<dyn Fn() -> bool + Send + Sync>> = OnceLock::new();

/// Asked at each click, whether it opens the panel.
pub fn panel_when(wanted: impl Fn() -> bool + Send + Sync + 'static) {
    let _ = WANTS_PANEL.set(Box::new(wanted));
}

/// Truncates to the buffer, keeping its final zero.
fn copy_text(buffer: &mut [u16], text: &str) {
    let mut used = 0;
    for c in text.chars() {
        let end = used + c.len_utf16();
        if end >= buffer.len() {
            break;
        }
        c.encode_utf16(&mut buffer[used..end]);
        used = end;
    }
}

/// Handles what tray-icon does not report: a click on a notification opens the window.
unsafe extern "system" fn on_tray_message(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    const TRAY_ICON_MESSAGE: u32 = 6002; // tray-icon's callback message
    if message == TRAY_ICON_MESSAGE && lparam as u32 == NIN_BALLOONUSERCLICK {
        ask_ui(window::WINDOW);
    }
    if message == WM_POWERBROADCAST
        && wparam as u32 == PBT_APMRESUMEAUTOMATIC
        && let Some(notify) = ON_RESUME.get()
    {
        notify();
    }
    if message == WM_WTSSESSION_CHANGE
        && let Some(notify) = ON_LOCK.get()
    {
        match wparam as u32 {
            WTS_SESSION_LOCK => notify(true),
            WTS_SESSION_UNLOCK => notify(false),
            _ => {}
        }
    }
    // SAFETY: forwards the arguments it was given.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

fn menu_texts() -> [&'static str; 3] {
    [
        say!("Open", "Abrir", "Abrir", "Öffnen"),
        say!(
            "Start with the system",
            "Iniciar com o sistema",
            "Iniciar con el sistema",
            "Mit dem System starten"
        ),
        say!("Quit", "Sair", "Salir", "Beenden"),
    ]
}

pub fn run() -> Result<()> {
    let [open, startup, quit] = menu_texts();
    let open = MenuItem::new(open, true, None);
    let startup = CheckMenuItem::new(startup, true, autostart::is_on(), None);
    let quit = MenuItem::new(quit, true, None);
    let menu = Menu::with_items(&[&open, &startup, &PredefinedMenuItem::separator(), &quit])?;
    let tray = TrayIconBuilder::new()
        .with_tooltip(APP_NAME)
        // The icon of the executable, see `build.rs`.
        .with_icon(Icon::from_resource(1, None)?)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()?;

    let window = tray.window_handle() as HWND;
    // SAFETY: the window belongs to this thread and the callback is a plain function.
    unsafe {
        SetWindowSubclass(window, Some(on_tray_message), 1, 0);
        if WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) == 0 {
            eprintln!("cannot watch the lock screen: {}", std::io::Error::last_os_error());
        }
    }
    let ready = Notifier::Ready(window as usize);
    if let Notifier::Waiting(list) = std::mem::replace(&mut *NOTIFIER.lock().unwrap(), ready) {
        list.iter().for_each(|(title, text, warning)| notify(title, text, *warning));
    }

    // Both handlers run on this thread, inside DispatchMessage.
    let quitter = Handle::for_this_thread();
    let (open_id, startup_id, quit_id) =
        (open.id().clone(), startup.id().clone(), quit.id().clone());
    STARTUP.set(Some(startup));
    ENTRIES.set(Some([open, quit]));
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        if event.id == open_id {
            ask_ui(window::WINDOW);
        } else if event.id == startup_id {
            STARTUP.with_borrow(|item| item.iter().for_each(change_startup));
        } else if event.id == quit_id {
            quitter.quit();
        }
    })));
    let clicks = Mutex::new(Clicks::default());
    TrayIconEvent::set_event_handler(Some(move |event| match event {
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } => {
            let click = clicks.lock().unwrap().up();
            if click && WANTS_PANEL.get().is_some_and(|wanted| wanted()) {
                ask_ui(window::PANEL);
            }
        }
        TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => {
            clicks.lock().unwrap().double();
            ask_ui(window::WINDOW);
        }
        _ => {}
    }));

    let result = message_loop();
    // Quitting the app closes its window too.
    if let Some(mut ui) = UI.lock().unwrap().take() {
        let _ = ui.kill();
        // The installer replaces its file as soon as this process ends.
        let _ = ui.wait();
    }
    result
}

fn message_loop() -> Result<()> {
    // SAFETY: `msg` is a valid MSG for the whole loop.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        loop {
            match GetMessageW(&mut msg, null_mut(), 0, 0) {
                0 => return Ok(()),
                -1 => bail!("message loop failed: {}", std::io::Error::last_os_error()),
                _ if msg.hwnd.is_null() && msg.message == OPEN_WINDOW => ask_ui(window::WINDOW),
                _ if msg.hwnd.is_null() && msg.message == SHOW_STARTUP => {
                    STARTUP.with_borrow(|item| {
                        item.iter().for_each(|item| item.set_checked(autostart::is_on()));
                    });
                }
                _ if msg.hwnd.is_null() && msg.message == TRANSLATE_MENU => translate_menu(),
                _ => {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}

/// Passes a word of `hub_ipc::window` to the window process, and starts that when it is needed.
fn ask_ui(command: &str) {
    let ui = &mut *UI.lock().unwrap();
    if is_running(ui) && ui.as_mut().is_some_and(|child| send(child, command).is_ok()) {
        return;
    }
    let started = spawn_ui().and_then(|mut child| {
        let sent = send(&mut child, command);
        // Kept even then, so that quitting ends it.
        *ui = Some(child);
        sent
    });
    if let Err(error) = started {
        eprintln!("cannot open the window: {error:#}");
    }
}

fn send(child: &mut Child, command: &str) -> Result<()> {
    // Only this process may pass on the right to come to the front, as it has the click.
    // SAFETY: takes no pointers.
    unsafe { AllowSetForegroundWindow(child.id()) };
    let input = child.stdin.as_mut().context("the window takes no commands")?;
    Ok(writeln!(input, "{command}")?)
}

/// The menu already changed the mark. It goes back when Windows refuses.
fn change_startup(item: &CheckMenuItem) {
    if let Err(error) = autostart::set(item.is_checked()) {
        eprintln!("cannot change the start with Windows: {error}");
        item.set_checked(autostart::is_on());
    }
}

fn spawn_ui() -> Result<Child> {
    let path = std::env::current_exe()?.with_file_name("hub-ui.exe");
    Command::new(&path)
        .arg(window::ARGUMENT)
        .stdin(Stdio::piped())
        .spawn()
        .with_context(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::copy_text;

    #[test]
    fn long_text_keeps_the_final_zero_and_whole_characters() {
        let mut buffer = [0u16; 4];
        copy_text(&mut buffer, "abcdef");
        assert_eq!(buffer, [97, 98, 99, 0]);
        let mut buffer = [0u16; 4];
        copy_text(&mut buffer, "ab🔋");
        assert_eq!(buffer, [97, 98, 0, 0]);
    }
}
