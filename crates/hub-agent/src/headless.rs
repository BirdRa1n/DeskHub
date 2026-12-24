//! Linux and macOS have no tray yet (phase 4): the agent only answers clients.

use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use anyhow::Result;
use hub_core::say;

type Signal = Arc<(Mutex<bool>, Condvar)>;

fn signal() -> &'static Signal {
    static SIGNAL: OnceLock<Signal> = OnceLock::new();
    SIGNAL.get_or_init(Signal::default)
}

#[derive(Clone)]
pub struct Handle;

impl Handle {
    pub fn for_this_thread() -> Self {
        Self
    }

    pub fn quit(&self) {
        let (done, wake) = &**signal();
        *done.lock().unwrap() = true;
        wake.notify_all();
    }

    /// The window is started by hand until there is a tray.
    pub fn open_window(&self) {}

    pub fn translate_menu(&self) {}

    pub fn set_startup(&self, _: bool) -> Result<(), String> {
        Err(say!(
            "Not available on this system yet.",
            "Ainda não disponível neste sistema.",
            "Aún no disponible en este sistema.",
            "Auf diesem System noch nicht verfügbar."
        )
        .into())
    }
}

pub fn startup() -> Option<bool> {
    None
}

pub fn let_others_raise() {}

/// Not needed yet: only the Windows installer replaces a running agent.
pub fn watch_end(_: u32) -> impl FnOnce(Duration) -> bool {
    |_| true
}

/// The window is not watched here.
pub fn window_open() -> bool {
    false
}

/// Desktop notifications come with the Linux and macOS phase.
pub fn notify(title: &str, text: &str, _warning: bool) {
    eprintln!("{title}: {text}");
}

/// There is no icon to click on.
pub fn panel_when(_: impl Fn() -> bool + Send + Sync + 'static) {}

/// Not watched yet: effects keep moving while the screen is locked.
pub fn watch_lock(_: impl Fn(bool) + Send + Sync + 'static) {}

/// Not watched yet either.
pub fn watch_sleep(_: impl Fn() + Send + Sync + 'static) {}

pub fn run() -> Result<()> {
    let (done, wake) = &**signal();
    drop(wake.wait_while(done.lock().unwrap(), |done| !*done).unwrap());
    Ok(())
}
