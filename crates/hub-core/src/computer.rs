//! What the computer tells about itself. Only to look at.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitKind {
    Processor,
    Memory,
    Graphics,
    Motherboard,
    Disk,
}

/// One part of the computer. What it does not tell is `None`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unit {
    pub kind: UnitKind,
    pub name: String,
    pub celsius: Option<u8>,
    /// Too warm from here on.
    pub limit: Option<u8>,
    /// How busy it is, or how full.
    pub percent: Option<u8>,
    /// Used and all.
    pub bytes: Option<(u64, u64)>,
    pub megahertz: Option<u32>,
    pub watts: Option<u32>,
}

impl Unit {
    pub fn new(kind: UnitKind, name: impl Into<String>) -> Self {
        Self {
            kind,
            name: name.into(),
            celsius: None,
            limit: None,
            percent: None,
            bytes: None,
            megahertz: None,
            watts: None,
        }
    }

    /// Also says how full it is.
    pub fn holds(self, used: u64, all: u64) -> Self {
        let percent = (used.min(all) * 100).checked_div(all).map(|p| p as u8);
        Self { bytes: Some((used, all)), percent, ..self }
    }

    pub fn is_hot(&self) -> bool {
        self.celsius.zip(self.limit).is_some_and(|(celsius, limit)| celsius >= limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_full_and_how_hot() {
        let disk = Unit::new(UnitKind::Disk, "a").holds(3, 4);
        assert_eq!(disk.percent, Some(75));
        assert_eq!(Unit::new(UnitKind::Disk, "a").holds(0, 0).percent, None);
        assert!(!disk.is_hot());
        assert!(Unit { celsius: Some(90), limit: Some(90), ..disk }.is_hot());
    }
}
