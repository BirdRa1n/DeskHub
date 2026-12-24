use serde::{Deserialize, Serialize};

/// A newer version of the app, from a release with a valid signature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewVersion {
    pub version: String,
    /// Of the download, in bytes.
    pub size: u64,
    /// What changed, as plain text.
    pub notes: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpdateStep {
    /// This copy was not installed, or there is no installer for this system.
    #[default]
    Unavailable,
    Idle,
    Checking,
    /// Percent.
    Downloading(u8),
    /// The agent ends soon, and the installer starts the new one.
    Installing,
}

/// What is known about updates of the app itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    pub step: UpdateStep,
    pub found: Option<NewVersion>,
    /// The last search that worked. Unix time in seconds.
    pub checked_at: Option<u64>,
    /// Why the last search or installation did not work, for the user.
    pub error: Option<String>,
}
