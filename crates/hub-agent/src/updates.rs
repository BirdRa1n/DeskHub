//! Looks for a newer version once a day and installs it when the user wants it, on one thread
//! that sleeps in between.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use hub_core::branding::APP_NAME;
use hub_core::{NewVersion, Update, UpdateStep};
use hub_update::{Refused, Release, Version};
use serde::{Deserialize, Serialize};

use crate::monitor::{Monitor, unix_now};
use crate::{shell, store};

/// All times are in seconds.
const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;
/// The network is often not there yet right after signing in.
const FIRST: u64 = 30;
/// How often to see whether the window was closed, when an update waits for that.
const WAIT: u64 = 600;
const MEMORY: &str = "update.json";

enum Event {
    Look,
    Install,
    /// The settings changed or the computer is back from sleep, which a wait does not count.
    Wake,
}

#[derive(Clone)]
pub struct Updates(Arc<Mutex<Sender<Event>>>);

impl Updates {
    pub fn start(monitor: Arc<Monitor>) -> Result<Self> {
        let (events, inbox) = mpsc::channel();
        // Only the installer leaves an uninstaller. Other copies have nothing to replace.
        let mut app = std::env::current_exe()?;
        app.pop();
        if cfg!(windows) && app.join("unins000.exe").exists() {
            let mut worker = Worker::new(monitor, app)?;
            thread::Builder::new().name("updates".into()).spawn(move || worker.run(&inbox))?;
        }
        Ok(Self(Arc::new(Mutex::new(events))))
    }

    pub fn look(&self) {
        self.send(Event::Look);
    }

    pub fn install(&self) {
        self.send(Event::Install);
    }

    pub fn wake(&self) {
        self.send(Event::Wake);
    }

    /// Nobody listens in a copy that was not installed.
    fn send(&self, event: Event) {
        let _ = self.0.lock().unwrap().send(event);
    }
}

/// Kept, so that nothing is said or tried again at every start.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    /// The last version that a notification told about.
    told: Option<String>,
    /// The last version whose installer was started.
    tried: Option<String>,
}

struct Worker {
    monitor: Arc<Monitor>,
    /// The folder of the installed copy.
    app: PathBuf,
    data: Option<PathBuf>,
    current: Version,
    memory: Memory,
    found: Option<Release>,
    shown: Update,
    /// When to look next. Unix time.
    due: u64,
}

impl Worker {
    fn new(monitor: Arc<Monitor>, app: PathBuf) -> Result<Self> {
        let data = store::data_dir();
        let memory = data.as_ref().map(|dir| store::load(&dir.join(MEMORY))).unwrap_or_default();
        let shown = Update { step: UpdateStep::Idle, ..Default::default() };
        monitor.set_update(shown.clone());
        let current = env!("CARGO_PKG_VERSION").parse()?;
        let due = unix_now() + FIRST;
        Ok(Self { monitor, app, data, current, memory, found: None, shown, due })
    }

    fn run(&mut self, inbox: &Receiver<Event>) {
        loop {
            let settings = self.monitor.settings();
            let now = unix_now();
            // The clock can be set back.
            self.due = self.due.min(now + DAY);
            let waits = settings.update_install && self.untried().is_some();
            let wait = match (settings.update_search, waits) {
                (true, true) => Some(self.due.saturating_sub(now).min(WAIT)),
                (true, false) => Some(self.due.saturating_sub(now)),
                (false, _) => None,
            };
            let event = match wait {
                Some(wait) => inbox.recv_timeout(Duration::from_secs(wait)),
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match event {
                Ok(Event::Look) => self.look(false),
                Ok(Event::Install) => self.install(true),
                Ok(Event::Wake) | Err(RecvTimeoutError::Timeout) => {
                    // Read again, because the wait can have been long.
                    let settings = self.monitor.settings();
                    if !settings.update_search {
                        continue;
                    }
                    if unix_now() >= self.due {
                        self.look(true);
                    }
                    if settings.update_install && self.untried().is_some() && !shell::window_open()
                    {
                        self.install(false);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// The new version, unless its installer was started before. One that fails is not started
    /// again without the user, as it would end the agent every time.
    fn untried(&self) -> Option<&Release> {
        let tried = self.memory.tried.as_deref();
        self.found.as_ref().filter(|release| tried != Some(&*release.version.to_string()))
    }

    fn show(&mut self, step: UpdateStep, error: Option<String>) {
        (self.shown.step, self.shown.error) = (step, error);
        self.monitor.set_update(self.shown.clone());
    }

    fn look(&mut self, alone: bool) {
        self.show(UpdateStep::Checking, None);
        // An installer that just started this agent has ended by now.
        if let Some(Err(error)) = self.downloads().map(|dir| hub_update::clear(&dir)) {
            eprintln!("updates: {error:#}");
        }
        let result = hub_update::look(self.current);
        self.due = unix_now() + pause(&result);
        let error = match result {
            Ok(found) => {
                self.shown.checked_at = Some(unix_now());
                self.shown.found = found.as_ref().map(|release| NewVersion {
                    version: release.version.to_string(),
                    size: release.size,
                    notes: release.notes.clone(),
                });
                self.found = found;
                let failed = self.found.is_some() && self.untried().is_none();
                failed.then(|| "The last try to install it did not work.".to_owned())
            }
            Err(error) => {
                eprintln!("updates: {error:#}");
                Some(explain(&error))
            }
        };
        self.show(UpdateStep::Idle, error);
        if alone {
            self.tell();
        }
    }

    /// Once per version, and not when it installs by itself.
    fn tell(&mut self) {
        let settings = self.monitor.settings();
        let Some(release) = self.found.as_ref().filter(|_| !settings.update_install) else {
            return;
        };
        let version = Some(release.version.to_string());
        if settings.notify && self.memory.told != version {
            let title = format!("{APP_NAME} {} is available", release.version);
            shell::notify(&title, "The settings show what is new and install it.", false);
            self.memory.told = version;
            self.remember();
        }
    }

    fn install(&mut self, by_user: bool) {
        let Some(release) = self.found.clone() else { return };
        self.show(UpdateStep::Downloading(0), None);
        if let Err(error) = self.replace(&release, by_user) {
            eprintln!("updates: {error:#}");
            if !by_user {
                // Found again in an hour, so a bad connection is not kept busy.
                self.due = unix_now() + HOUR;
                (self.found, self.shown.found) = (None, None);
            }
            self.show(UpdateStep::Idle, Some(explain(&error)));
        }
    }

    /// Returns only when it did not work: otherwise the installer ends this process.
    fn replace(&mut self, release: &Release, by_user: bool) -> Result<()> {
        let data = self.data.clone().context("there is no folder for the download")?;
        let downloads = self.downloads().context("there is no folder for the download")?;
        let mut last = 0;
        let ready = release.download(&downloads, |percent| {
            if percent != last {
                last = percent;
                self.show(UpdateStep::Downloading(percent), None);
            }
        })?;
        self.memory.tried = Some(release.version.to_string());
        self.remember();
        self.show(UpdateStep::Installing, None);
        let status = ready.run(&self.app, &data.join("update.log"), by_user)?.wait()?;
        anyhow::bail!("the installer ended with {status}")
    }

    /// Used only for this, as it is emptied.
    fn downloads(&self) -> Option<PathBuf> {
        self.data.as_ref().map(|dir| dir.join("updates"))
    }

    fn remember(&self) {
        let Some(dir) = &self.data else { return };
        let saved = serde_json::to_vec(&self.memory)
            .map_err(Into::into)
            .and_then(|json| store::replace(&dir.join(MEMORY), &json));
        if let Err(error) = saved {
            eprintln!("cannot save {MEMORY}: {error}");
        }
    }
}

/// Seconds until the next look.
fn pause<T>(result: &Result<T>) -> u64 {
    match result {
        Ok(_) => DAY,
        Err(error) => {
            let wanted = error.downcast_ref::<Refused>().and_then(|refused| refused.retry_after);
            wanted.unwrap_or(HOUR).clamp(HOUR, DAY)
        }
    }
}

/// For the user. The exact error goes to the console.
fn explain(error: &anyhow::Error) -> String {
    match error.downcast_ref::<Refused>().map(|refused| refused.status) {
        Some(404) => "There is no published version yet.".into(),
        Some(403 | 429) => "The server has too many requests now. Try again later.".into(),
        _ => {
            let text = error.to_string();
            let mut rest = text.chars();
            let first = rest.next().into_iter().flat_map(char::to_uppercase);
            first.chain(rest).chain(['.']).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(status: u32, retry_after: Option<u64>) -> Result<()> {
        Err(Refused { status, retry_after }.into())
    }

    #[test]
    fn looks_once_a_day_and_waits_as_long_as_the_server_wants() {
        assert_eq!(pause(&Ok(())), DAY);
        assert_eq!(pause::<()>(&Err(anyhow::anyhow!("no connection"))), HOUR);
        assert_eq!(pause(&refused(429, Some(1))), HOUR);
        assert_eq!(pause(&refused(429, Some(7200))), 7200);
        assert_eq!(pause(&refused(503, Some(u64::MAX))), DAY);
    }

    #[test]
    fn errors_are_sentences() {
        assert_eq!(explain(&anyhow::anyhow!("no connection (code 5)")), "No connection (code 5).");
        assert!(explain(&refused(429, None).unwrap_err()).contains("too many"));
        assert!(explain(&refused(404, None).unwrap_err()).contains("no published version"));
    }
}
