//! Linux and macOS have no tray yet (phase 4): the agent only answers clients.

use std::sync::{Arc, Condvar, Mutex, OnceLock};

use anyhow::Result;

type Signal = Arc<(Mutex<bool>, Condvar)>;

fn signal() -> &'static Signal {
    static SIGNAL: OnceLock<Signal> = OnceLock::new();
    SIGNAL.get_or_init(Signal::default)
}

#[derive(Clone)]
pub struct Quitter;

impl Quitter {
    pub fn for_this_thread() -> Self {
        Self
    }

    pub fn quit(&self) {
        let (done, wake) = &**signal();
        *done.lock().unwrap() = true;
        wake.notify_all();
    }
}

pub fn run() -> Result<()> {
    let (done, wake) = &**signal();
    drop(wake.wait_while(done.lock().unwrap(), |done| !*done).unwrap());
    Ok(())
}
