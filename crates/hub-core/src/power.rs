//! What is learned about a battery: how long it lasts, how fast it charges, and its charges.

use serde::{Deserialize, Serialize};

use crate::{Language, say};

/// Time on a charger. Levels are `None` when nobody could read them near that moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Charge {
    /// Unix time in seconds.
    pub from: u64,
    pub to: u64,
    pub before: Option<u8>,
    pub after: Option<u8>,
}

impl Charge {
    pub fn seconds(&self) -> u64 {
        self.to.saturating_sub(self.from)
    }
}

/// Estimates are `None` until enough was seen of this device.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Power {
    /// When the current charge began.
    pub charging_since: Option<u64>,
    /// The last finished one.
    pub last_charge: Option<Charge>,
    /// Seconds of use until it is empty.
    pub use_left: Option<u64>,
    /// Seconds of use from a full battery.
    pub full_use: Option<u64>,
    /// When it should be full, while it charges. Unix time in seconds.
    pub full_at: Option<u64>,
}

/// The colors of the window. Each has a light and a dark form.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Palette {
    #[default]
    Graphite,
    Cobalt,
    Plum,
    Moss,
    Amber,
    Forest,
    Electric,
    Sky,
    Lavender,
    Coral,
    Sepia,
    Dracula,
    Nord,
    Synthwave,
    Coffee,
    Sakura,
    Ocean,
    Mint,
    Sunset,
    Cherry,
    Tokyo,
    Solarized,
    Neon,
    /// Made from `Settings::accent`.
    Custom,
}

impl Palette {
    /// In the order in which they are shown.
    pub const ALL: [Self; 24] = [
        Self::Graphite,
        Self::Sakura,
        Self::Cobalt,
        Self::Ocean,
        Self::Plum,
        Self::Moss,
        Self::Amber,
        Self::Sunset,
        Self::Forest,
        Self::Mint,
        Self::Electric,
        Self::Sky,
        Self::Lavender,
        Self::Coral,
        Self::Cherry,
        Self::Sepia,
        Self::Solarized,
        Self::Dracula,
        Self::Tokyo,
        Self::Nord,
        Self::Synthwave,
        Self::Neon,
        Self::Coffee,
        Self::Custom,
    ];
}

/// Which form of a palette the window has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// As the system is at the moment.
    #[default]
    System,
    Light,
    Dark,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];
}

/// What is behind the content in Panel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ground {
    /// The one of the palette.
    #[default]
    Palette,
    Neutral,
    Warm,
    Cool,
    Tinted,
    Contrast,
}

impl Ground {
    pub const ALL: [Self; 6] =
        [Self::Palette, Self::Neutral, Self::Warm, Self::Cool, Self::Tinted, Self::Contrast];
}

/// How the window is laid out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Design {
    /// Every device in one list, with a sidebar.
    #[default]
    Panel,
    /// One device at a time, filling the window.
    Stage,
}

/// Choices that concern the whole program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Off silences every device, whatever its own rule says.
    pub notify: bool,
    pub notify_charged: bool,
    /// Also when little time of use is left, before the limit of the device is reached.
    pub notify_early: bool,
    /// Look for new versions of the app once a day.
    pub update_search: bool,
    /// Also install them, while the window is closed. Only after the user chose it.
    pub update_install: bool,
    pub palette: Palette,
    pub mode: Mode,
    pub ground: Ground,
    /// `0xRRGGBB`, only for `Palette::Custom`.
    pub accent: u32,
    pub design: Design,
    /// A click on the tray icon opens a small panel.
    pub tray_panel: bool,
    /// The user has seen the guide of the first start, or skipped it. Settings from before there
    /// was one do not say it, and their user knows the app.
    pub welcomed: bool,
    /// `None` follows the system.
    pub language: Option<Language>,
}

impl Settings {
    /// The language to show, where the system uses `locale`.
    pub fn language(&self, locale: Option<&str>) -> Language {
        self.language.unwrap_or_else(|| Language::of_system(locale.unwrap_or_default()))
    }

    /// Seconds of use left that count as little.
    pub const EARLY: u64 = 2 * 3600;
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            notify: true,
            notify_charged: true,
            notify_early: true,
            update_search: true,
            update_install: false,
            palette: Palette::default(),
            mode: Mode::default(),
            ground: Ground::default(),
            accent: 0x7A4DFF,
            design: Design::default(),
            tray_panel: false,
            welcomed: true,
            language: None,
        }
    }
}

/// "35 min", "2 h 10 min", "14 h", "3 days".
pub fn duration(seconds: u64) -> String {
    let minutes = (seconds + 30) / 60;
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{} min", m.max(1)),
        (h, 0) if h < 10 => format!("{h} h"),
        (h, m) if h < 10 => format!("{h} h {m} min"),
        (h, _) if h < 72 => format!("{h} h"),
        (h, _) => say!(["{} days", "{} dias", "{} días", "{} Tage"], (h + 12) / 24),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_goes_before_the_system() {
        let mut settings = Settings::default();
        assert_eq!(settings.language(Some("es-MX")), Language::Spanish);
        assert_eq!(settings.language(None), Language::English);
        settings.language = Some(Language::German);
        assert_eq!(settings.language(Some("es-MX")), Language::German);
    }

    #[test]
    fn durations_get_coarser() {
        let said = [10, 35 * 60, 7800, 7200, 14 * 3600 + 900, 80 * 3600].map(duration);
        assert_eq!(said, ["1 min", "35 min", "2 h 10 min", "2 h", "14 h", "3 days"]);
    }
}
