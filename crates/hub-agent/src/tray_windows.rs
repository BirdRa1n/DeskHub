//! Tray icon and the Win32 message loop it needs. The loop sleeps until a message arrives.

use std::cell::RefCell;
use std::process::{Child, Command};
use std::ptr::null_mut;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use hub_core::branding::APP_NAME;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, TrayIconBuilder, TrayIconEvent};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    TranslateMessage, WM_QUIT,
};

#[derive(Clone)]
pub struct Quitter(u32);

impl Quitter {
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
}

thread_local! {
    static UI: RefCell<Option<Child>> = const { RefCell::new(None) };
}

pub fn run() -> Result<()> {
    let open = MenuItem::new("Open", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let menu = Menu::with_items(&[&open, &quit])?;
    let _tray = TrayIconBuilder::new()
        .with_tooltip(APP_NAME)
        .with_icon(icon()?)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()?;

    // Both handlers run on this thread, inside DispatchMessage.
    let quitter = Quitter::for_this_thread();
    let (open_id, quit_id) = (open.id().clone(), quit.id().clone());
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        if event.id == open_id {
            open_ui();
        } else if event.id == quit_id {
            quitter.quit();
        }
    })));
    TrayIconEvent::set_event_handler(Some(|event| {
        if let TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } = event {
            open_ui();
        }
    }));

    let result = message_loop();
    // Quitting the app closes its window too.
    if let Some(mut ui) = UI.take() {
        let _ = ui.kill();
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
                _ => {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}

fn open_ui() {
    UI.with_borrow_mut(|ui| {
        if ui.as_mut().is_some_and(|child| matches!(child.try_wait(), Ok(None))) {
            return; // already open
        }
        match spawn_ui() {
            Ok(child) => *ui = Some(child),
            Err(error) => eprintln!("cannot open the window: {error:#}"),
        }
    });
}

fn spawn_ui() -> Result<Child> {
    let path = std::env::current_exe()?.with_file_name("hub-ui.exe");
    Command::new(&path).spawn().with_context(|| path.display().to_string())
}

/// A plain battery glyph. Placeholder until the visual identity is chosen.
fn icon() -> Result<Icon> {
    const SIZE: usize = 32;
    let mut rgba = vec![0; SIZE * SIZE * 4];
    for (i, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i % SIZE, i / SIZE);
        let body = (2..27).contains(&x) && (8..24).contains(&y);
        let hollow = (5..24).contains(&x) && (11..21).contains(&y);
        let charge = (7..18).contains(&x) && (13..19).contains(&y);
        let tip = (27..30).contains(&x) && (13..19).contains(&y);
        if (body && !hollow) || charge || tip {
            *pixel = [0x35, 0xC7, 0x8A, 0xFF];
        }
    }
    Ok(Icon::from_rgba(rgba, SIZE as u32, SIZE as u32)?)
}
