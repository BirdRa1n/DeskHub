//! The languages of the app. Every text stands in the code in all of them, see `say!`, so a
//! missing translation does not compile.

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[default]
    English,
    /// As in Brazil.
    Portuguese,
    Spanish,
    German,
}

static CURRENT: AtomicU8 = AtomicU8::new(Language::English as u8);

thread_local! {
    static HERE: Cell<Option<Language>> = const { Cell::new(None) };
}

impl Language {
    pub const ALL: [Self; 4] = [Self::English, Self::Portuguese, Self::Spanish, Self::German];

    /// In the language itself, so that anyone finds their own.
    pub fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Portuguese => "Português (Brasil)",
            Self::Spanish => "Español",
            Self::German => "Deutsch",
        }
    }

    /// From what a system says, such as "pt-BR" or "de_AT.UTF-8". English for all others.
    pub fn of_system(locale: &str) -> Self {
        let code = locale.split(['-', '_', '.', '@']).next().unwrap_or_default();
        match code.to_ascii_lowercase().as_str() {
            "pt" => Self::Portuguese,
            "es" => Self::Spanish,
            "de" => Self::German,
            _ => Self::English,
        }
    }

    pub fn current() -> Self {
        HERE.get().unwrap_or_else(|| Self::ALL[usize::from(CURRENT.load(Ordering::Relaxed))])
    }

    /// For the whole process, from now on.
    pub fn set(self) {
        CURRENT.store(self as u8, Ordering::Relaxed);
    }

    /// Only for what `then` says on this thread. Tests run beside each other and need it.
    pub fn during<T>(self, then: impl FnOnce() -> T) -> T {
        let before = HERE.replace(Some(self));
        let result = then();
        HERE.set(before);
        result
    }
}

/// A text in the current language: English, Portuguese, Spanish, German. In brackets they are
/// formats, with their arguments behind them.
#[macro_export]
macro_rules! say {
    ([$en:literal, $pt:literal, $es:literal, $de:literal $(,)?] $(, $arg:expr)* $(,)?) => {
        match $crate::Language::current() {
            $crate::Language::English => format!($en $(, $arg)*),
            $crate::Language::Portuguese => format!($pt $(, $arg)*),
            $crate::Language::Spanish => format!($es $(, $arg)*),
            $crate::Language::German => format!($de $(, $arg)*),
        }
    };
    ($en:literal, $pt:literal, $es:literal, $de:literal $(,)?) => {
        match $crate::Language::current() {
            $crate::Language::English => $en,
            $crate::Language::Portuguese => $pt,
            $crate::Language::Spanish => $es,
            $crate::Language::German => $de,
        }
    };
}

/// The name of a device, a fan or a sensor. Those of a maker stay as they are. Drivers and the
/// helper use English for the few that they make up themselves.
pub fn local_name(name: &str) -> String {
    let numbered = |prefix: &str| name.strip_prefix(prefix).filter(|n| n.parse::<u8>().is_ok());
    // The number comes first, so that it stays when a long name is cut.
    if let Some(n) = numbered("Motherboard fan ") {
        return say!([
            "Motherboard fan {n}",
            "Ventoinha {n} (placa-mãe)",
            "Ventilador {n} (placa base)",
            "Lüfter {n} (Mainboard)",
        ]);
    }
    if let Some(n) = numbered("Graphics card fan ") {
        return say!([
            "Graphics card fan {n}",
            "Ventoinha {n} (placa de vídeo)",
            "Ventilador {n} (tarjeta gráfica)",
            "Lüfter {n} (Grafikkarte)",
        ]);
    }
    match name {
        "Wireless mouse" => {
            say!("Wireless mouse", "Mouse sem fio", "Ratón inalámbrico", "Funkmaus")
        }
        "Wireless keyboard" => {
            say!("Wireless keyboard", "Teclado sem fio", "Teclado inalámbrico", "Funktastatur")
        }
        "Wireless headset" => {
            say!("Wireless headset", "Headset sem fio", "Auriculares inalámbricos", "Funk-Headset")
        }
        "Wireless controller" => {
            say!("Wireless controller", "Controle sem fio", "Mando inalámbrico", "Funk-Controller")
        }
        "Wireless device" => say!(
            "Wireless device",
            "Dispositivo sem fio",
            "Dispositivo inalámbrico",
            "Drahtloses Gerät"
        ),
        "RGB memory" => say!("RGB memory", "Memória RGB", "Memoria RGB", "RGB-Speicher"),
        "Processor" => say!("Processor", "Processador", "Procesador", "Prozessor"),
        "Motherboard" => say!("Motherboard", "Placa-mãe", "Placa base", "Mainboard"),
        other => other,
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systems_say_it_in_many_ways() {
        let of = Language::of_system;
        assert_eq!(["pt-BR", "pt_PT.UTF-8", "PT"].map(of), [Language::Portuguese; 3]);
        assert_eq!(["es-MX", "es-419"].map(of), [Language::Spanish; 2]);
        assert_eq!(["de_AT@euro", "de"].map(of), [Language::German; 2]);
        assert_eq!(["en-US", "fr-FR", "C", "", "est"].map(of), [Language::English; 5]);
    }

    #[test]
    fn a_text_follows_the_language() {
        let text = |n: u8| (say!("a", "b", "c", "d"), say!(["{n} {}", "{} {n}", "{}", "{}"], "x"));
        assert_eq!(text(1), ("a", "1 x".into()));
        assert_eq!(Language::Portuguese.during(|| text(1)), ("b", "x 1".into()));
        assert_eq!(text(1).0, "a", "it is over");
    }

    #[test]
    fn names_of_makers_stay() {
        Language::German.during(|| {
            assert_eq!(local_name("Motherboard fan 2"), "Lüfter 2 (Mainboard)");
            assert_eq!(local_name("Motherboard fan X"), "Motherboard fan X");
            assert_eq!(local_name("Logitech G435"), "Logitech G435");
        });
    }
}
