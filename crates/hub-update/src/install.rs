//! From a release to its running installer.

use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

use crate::{Release, http};

/// A checked installer. While this exists, no other program can change the file.
#[derive(Debug)]
pub struct Ready {
    path: PathBuf,
    /// Keeps the file locked until the installer runs from it.
    _lock: File,
}

impl Release {
    /// Downloads the installer to `dir`, a folder only for this, which is emptied first.
    /// What was interrupted or refused is removed.
    pub fn download(&self, dir: &Path, progress: impl FnMut(u8)) -> Result<Ready> {
        let result = self.fetch(dir, progress);
        if result.is_err() {
            let _ = clear(dir); // the next download tries again
        }
        result
    }

    fn fetch(&self, dir: &Path, mut progress: impl FnMut(u8)) -> Result<Ready> {
        clear(dir)?;
        fs::create_dir_all(dir)?;
        let part = dir.join("download.part");
        let mut file = File::create_new(&part)?;
        let mut done = 0;
        http::get(&self.url(), self.size, |bytes| {
            file.write_all(bytes).context("the update cannot be saved")?;
            done += bytes.len() as u64;
            progress((done * 100 / self.size) as u8);
            Ok(())
        })?;
        drop(file);
        let path = dir.join(&self.file);
        fs::rename(&part, &path)?;
        self.check(path)
    }

    /// Locks the file first and then reads it, so what was checked is what runs.
    fn check(&self, path: PathBuf) -> Result<Ready> {
        let mut file = open_locked(&path)?;
        ensure!(file.metadata()?.len() == self.size, "the download is incomplete");
        let mut hash = Sha256::new();
        let mut buffer = [0; 16 << 10];
        loop {
            match file.read(&mut buffer)? {
                0 => break,
                count => hash.update(&buffer[..count]),
            }
        }
        ensure!(hash.finalize()[..] == self.sha256, "the download is not what was published");
        Ok(Ready { path, _lock: file })
    }
}

impl Ready {
    /// Starts the installer without questions. It asks the running agent to end, replaces the
    /// copy in `app` and starts the new agent, with its window if `open`.
    pub fn run(self, app: &Path, log: &Path, open: bool) -> Result<Child> {
        let option = |name: &str, path: &Path| {
            let mut option = std::ffi::OsString::from(name);
            option.push(path);
            option
        };
        let mut command = Command::new(&self.path);
        command.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-"]);
        command.arg(option("/DIR=", app)).arg(option("/LOG=", log));
        if open {
            command.arg("/OPENWINDOW=1");
        }
        command.spawn().context("the installer cannot start")
    }
}

/// Removes what earlier downloads left.
pub fn clear(dir: &Path) -> Result<()> {
    match fs::remove_dir_all(dir) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).context("an earlier update cannot be removed")
        }
        _ => Ok(()),
    }
}

#[cfg(windows)]
fn open_locked(path: &Path) -> Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;
    Ok(File::options().read(true).share_mode(FILE_SHARE_READ).open(path)?)
}

#[cfg(not(windows))]
fn open_locked(path: &Path) -> Result<File> {
    Ok(File::open(path)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With a folder of its own, removed at the end.
    fn check(name: &str, content: &[u8], then: impl FnOnce(&Path, Result<Ready>)) {
        let release = Release {
            version: "0.2.0".parse().unwrap(),
            size: 3,
            notes: String::new(),
            file: "setup.exe".into(),
            sha256: Sha256::digest(b"abc").into(),
        };
        let dir = std::env::temp_dir().join(format!("hub-update-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(&release.file);
        fs::write(&path, content).unwrap();
        then(&path, release.check(path.clone()));
        clear(&dir).unwrap();
        clear(&dir).unwrap(); // nothing there is fine too
        assert!(!dir.exists());
    }

    #[test]
    fn a_checked_file_cannot_change_any_more() {
        check("same", b"abc", |path, ready| {
            let ready = ready.unwrap();
            if cfg!(windows) {
                assert!(fs::write(path, b"abd").is_err());
                assert!(fs::remove_file(path).is_err());
                assert!(fs::rename(path, path.with_extension("old")).is_err());
            }
            drop(ready);
        });
    }

    #[test]
    fn altered_and_incomplete_files_never_run() {
        let error = |result: Result<Ready>| result.unwrap_err().to_string();
        check("altered", b"abd", |_, ready| assert!(error(ready).contains("published")));
        check("short", b"ab", |_, ready| assert!(error(ready).contains("incomplete")));
        check("long", b"abcd", |_, ready| assert!(error(ready).contains("incomplete")));
    }
}
