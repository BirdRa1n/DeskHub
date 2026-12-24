use std::fmt;
use std::str::FromStr;

use anyhow::{Error, Result, bail};

/// Three numbers. Nothing else is published, so there are no words such as "beta" to compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u16; 3]);

impl FromStr for Version {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        let parts: Vec<u16> = text.split('.').map_while(|part| part.parse().ok()).collect();
        // Written back, it must be the same: no "+1", no "01" and nothing after it.
        match parts.try_into().map(Self) {
            Ok(version) if version.to_string() == text => Ok(version),
            _ => bail!("{text:?} is not a version"),
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

#[cfg(test)]
mod tests {
    use super::Version;

    fn version(text: &str) -> Version {
        text.parse().unwrap()
    }

    #[test]
    fn compares_numbers_and_not_text() {
        let sorted = ["0.1.0", "0.1.9", "0.1.10", "0.2.0", "0.10.0", "1.0.0"].map(version);
        assert!(sorted.is_sorted());
        assert!(version("0.2.0") > version("0.1.99"));
        assert!(version("0.2.0") == version("0.2.0"));
    }

    #[test]
    fn takes_only_three_plain_numbers() {
        for text in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "v1.2.3",
            "1.2.3-beta",
            "+1.2.3",
            "1.02.3",
            "1.2.",
            " 1.2.3",
            "1.2.70000",
            "-1.2.3",
        ] {
            assert!(text.parse::<Version>().is_err(), "{text:?}");
        }
        assert!(env!("CARGO_PKG_VERSION").parse::<Version>().is_ok());
    }
}
