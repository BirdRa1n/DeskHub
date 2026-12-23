/// Why a reading has (or lacks) a level. "No answer" and "the receiver says it is off" are
/// different facts and must never be merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Fresh,
    /// The device stopped broadcasting, which is what it does while it sleeps.
    Asleep,
    /// The receiver answered and reported no wireless link.
    Offline,
    /// The device answers, but does not include its level in the current mode.
    Unavailable,
    /// On its cable, where it cannot be asked for its level.
    Wired,
    /// A query got no valid answer.
    NoResponse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryReading {
    pub outcome: Outcome,
    pub percent: Option<u8>,
    /// `None` when the protocol does not report power state.
    pub charging: Option<bool>,
}

impl BatteryReading {
    pub fn fresh(percent: Option<u8>, charging: Option<bool>) -> Self {
        Self { outcome: Outcome::Fresh, percent, charging }
    }

    pub fn missing(outcome: Outcome) -> Self {
        Self { outcome, percent: None, charging: None }
    }
}
