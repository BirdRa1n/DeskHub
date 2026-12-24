//! What the window says about a device. An old level is always presented with its time.

use std::sync::OnceLock;

use gpui::SharedString;
use hub_core::{
    BorrowedState, Design, Desk, DeviceKind, DeviceState, Direction, Effect, Fan, FanFault,
    FanMode, FanReport, FanRule, FanState, Ground, HelperState, Language, LightStatus, Lighting,
    Lights, Link, Mode, Palette, Profile, Sensor, Settings, Snapshot, Status, Update, UpdateStep,
    branding::APP_NAME, duration, local_name, say,
};
use jiff::{Timestamp, Zoned};

use crate::guide::Step;

pub fn no_devices() -> &'static str {
    say!(
        "Plug in the receiver, turn on Bluetooth or use the cable. The list updates by \
                     itself.",
        "Conecte o receptor, ligue o Bluetooth ou use o cabo. A lista se atualiza sozinha.",
        "Conecta el receptor, activa el Bluetooth o usa el cable. La lista se actualiza sola.",
        "Schließen Sie den Empfänger an, schalten Sie Bluetooth ein oder nutzen Sie \
                     das Kabel. Die Liste aktualisiert sich selbst."
    )
}

/// Follows the language that the agent knows, and says the names in it. Everything from the agent
/// goes through here before it is shown.
pub fn receive(snapshot: &mut Snapshot) {
    follow(&snapshot.settings);
    for device in snapshot.devices.iter_mut().chain(&mut snapshot.unknown) {
        device.name = local_name(&device.name);
    }
}

pub fn receive_fans(report: &mut FanReport) {
    let fans = report.fans.iter_mut().map(|fan| &mut fan.name);
    for name in fans.chain(report.sensors.iter_mut().map(|sensor| &mut sensor.name)) {
        *name = local_name(name);
    }
}

/// Another language of the system counts from the next start of the window.
pub fn follow(settings: &Settings) {
    static SYSTEM: OnceLock<Option<String>> = OnceLock::new();
    settings.language(SYSTEM.get_or_init(sys_locale::get_locale).as_deref()).set();
}

/// Short state for lists, such as "Sleeping, seen at 12:20".
pub fn summary(device: &DeviceState, now: &Zoned) -> String {
    let title = title(device);
    match (device.status, seen(device, now)) {
        (Status::PluggedIn, Some(seen)) if device.is_on_cable() => match full_in(device, now) {
            Some(left) => {
                title.to_owned()
                    + &say!([
                        ", full in about {left}",
                        ", cheia em cerca de {left}",
                        ", completa en unos {left}",
                        ", noch etwa {left}"
                    ])
            }
            None => {
                let level = device.level.map_or(0, |l| l.percent);
                say!([
                    "{title}, had {level}% {seen}",
                    "{title}, tinha {level}% {seen}",
                    "{title}, tenía {level}% {seen}",
                    "{title}, hatte {level}% {seen}"
                ])
            }
        },
        (Status::Active, _) if device.is_charging() => {
            let mut text = title.to_owned();
            if device.link == Link::Usb {
                text += match device.is_charged() {
                    true => say!(
                        ", fully charged",
                        ", carga completa",
                        ", carga completa",
                        ", voll geladen"
                    ),
                    false => say!(", charging", ", carregando", ", cargando", ", lädt"),
                };
            }
            if let Some(since) = device.power.charging_since.filter(|_| !device.is_charged()) {
                text += &say!(
                    [" for {}", " há {}", " desde hace {}", " schon {}"],
                    duration(unix(now).saturating_sub(since))
                );
            }
            if let Some(left) = full_in(device, now) {
                text += &say!([
                    ", full in about {left}",
                    ", cheia em cerca de {left}",
                    ", completa en unos {left}",
                    ", noch etwa {left}"
                ]);
            }
            text
        }
        (Status::Active, _) => match device.power.use_left {
            Some(left) => say!(
                [
                    "{title}, about {} left",
                    "{title}, cerca de {} restantes",
                    "{title}, quedan unos {}",
                    "{title}, noch etwa {}"
                ],
                duration(left)
            ),
            None if matches!(device.link, Link::Usb | Link::Receiver) && !device.is_low() => {
                title.into()
            }
            None => format!("{title}, {}", link(device.link)),
        },
        (
            Status::Asleep | Status::Disconnected | Status::NoReading | Status::Unavailable,
            Some(seen),
        ) => {
            say!([
                "{title}, seen {seen}",
                "{title}, visto {seen}",
                "{title}, visto {seen}",
                "{title}, gesehen {seen}"
            ])
        }
        _ => title.into(),
    }
}

/// The level where there is room for a few letters, and whether it is on its cable.
pub fn level(device: &DeviceState) -> Option<String> {
    device.level?;
    Some(match device.link {
        Link::Usb => format!("{} {}", "USB", last_level(device)),
        _ => last_level(device),
    })
}

/// Also one from before.
pub fn last_level(device: &DeviceState) -> String {
    device.level.map(|l| format!("{}%", l.percent)).unwrap_or_default()
}

/// The state for the tray panel, where the level stands beside it.
pub fn brief(device: &DeviceState, now: &Zoned) -> String {
    let left = device.power.use_left.filter(|_| device.status == Status::Active);
    match (full_in(device, now), left) {
        (Some(full), _) if device.is_charging() => say!([
            "Full in {full}",
            "Cheia em {full}",
            "Completa en {full}",
            "Noch {full} bis voll"
        ]),
        (_, Some(left)) if !device.is_charging() => {
            say!(["{} left", "{} restantes", "Quedan {}", "Noch {}"], duration(left))
        }
        _ => summary(device, now),
    }
}

pub fn headline(snapshot: &Snapshot) -> String {
    match snapshot.devices.iter().filter(|d| d.is_low()).count() {
        0 => overview(snapshot).trim_end_matches('.').into(),
        1 => say!(
            "One needs charging",
            "Um precisa de carga",
            "Uno necesita carga",
            "Eines muss geladen werden"
        )
        .into(),
        n => say!([
            "{n} need charging",
            "{n} precisam de carga",
            "{n} necesitan carga",
            "{n} müssen geladen werden"
        ]),
    }
}

/// What the lights show, by the name of the profile where there is one. `None` without lights.
pub fn lights_now(desk: &Desk, devices: &[DeviceState]) -> Option<String> {
    devices.iter().find(|d| d.lights.is_some())?;
    let profile = desk.profiles.iter().find(|p| desk.uses(p, devices));
    Some(match (profile, desk.shared) {
        (Some(profile), _) => profile.name.clone(),
        (None, Some(shared)) => effect(shared.effect).into(),
        (None, None) => say!("Each its own", "Individuais", "Individuales", "Jedes eigene").into(),
    })
}

/// The first temperature, and who decides the speeds.
pub fn fans_now(report: &FanReport, rules: &[FanRule]) -> String {
    if report.fans.iter().any(|f| f.state == FanState::TooHot) {
        return say!("Too hot", "Quente demais", "Demasiado calor", "Zu heiß").into();
    }
    let mode = |fan: &Fan| match rules.iter().find(|r| r.id == fan.id).map(|r| &r.mode) {
        None | Some(FanMode::Auto) => say!("automatic", "automático", "automático", "automatisch"),
        Some(FanMode::Fixed(_)) => say!("fixed", "fixo", "fijo", "fest"),
        Some(FanMode::Curve { .. }) => say!("curve", "curva", "curva", "Kurve"),
    };
    let mut modes = report.fans.iter().map(mode);
    let Some(first) = modes.next() else {
        return say!(
            "No fans found",
            "Nenhuma ventoinha",
            "Sin ventiladores",
            "Keine Lüfter gefunden"
        )
        .into();
    };
    let mode = if modes.all(|mode| mode == first) {
        first
    } else {
        say!("mixed", "misto", "mixto", "gemischt")
    };
    match report.sensors.iter().find_map(|s| s.celsius) {
        Some(celsius) => format!("{celsius} °C, {mode}"),
        None => mode[..1].to_uppercase() + &mode[1..],
    }
}

fn unix(now: &Zoned) -> u64 {
    now.timestamp().as_second().max(0) as u64
}

/// `None` also when that time has passed.
fn full_in(device: &DeviceState, now: &Zoned) -> Option<String> {
    let left = device.power.full_at?.checked_sub(unix(now)).filter(|left| *left >= 60)?;
    Some(duration(left))
}

/// What is known about the time that the battery lasts: name, value and explanation.
pub fn battery_life(device: &DeviceState) -> (&'static str, String, String) {
    let about = |time| say!(["About {}", "Cerca de {}", "Unos {}", "Etwa {}"], duration(time));
    let full = |time| {
        say!(
            [
                "A full battery lasts about {}, going by how you use it.",
                "Uma bateria cheia dura cerca de {}, pelo seu uso.",
                "Una batería completa dura unos {}, según tu uso.",
                "Ein voller Akku hält etwa {}, nach Ihrer Nutzung geschätzt."
            ],
            duration(time)
        )
    };
    match (device.power.use_left, device.power.full_use) {
        (Some(left), Some(all)) => (
            say!("Use left", "Uso restante", "Uso restante", "Restliche Nutzung"),
            about(left),
            full(all),
        ),
        (None, Some(all)) => (
            say!(
                "A full battery lasts",
                "Uma bateria cheia dura",
                "Una batería completa dura",
                "Ein voller Akku hält"
            ),
            about(all),
            say!(
                "Going by how you use it.",
                "Estimado pelo seu uso.",
                "Estimado según tu uso.",
                "Nach Ihrer Nutzung geschätzt."
            )
            .into(),
        ),
        _ => {
            let part = if device.coarse { 20 } else { 10 };
            let hint = say!([
                "Shown after an hour of use and {part}% of the battery.",
                "Aparece após uma hora de uso e {part}% da bateria.",
                "Aparece tras una hora de uso y un {part}% de la batería.",
                "Erscheint nach einer Stunde Nutzung und {part}% des Akkus."
            ]);
            (
                say!("Use left", "Uso restante", "Uso restante", "Restliche Nutzung"),
                say!("Learning", "Aprendendo", "Aprendiendo", "Wird ermittelt").into(),
                hint,
            )
        }
    }
}

/// The running charge, or the last one: name, value and explanation.
pub fn charge(device: &DeviceState, now: &Zoned) -> Option<(&'static str, String, String)> {
    if let Some(since) = device.power.charging_since {
        let hint = match full_in(device, now) {
            _ if device.is_charged() => say!(
                "Fully charged. You can unplug it.",
                "Carga completa. Você pode desconectar.",
                "Carga completa. Puedes desconectarlo.",
                "Voll geladen. Sie können das Kabel abziehen."
            )
            .into(),
            Some(left) => say!([
                "Full in about {left}, going by earlier charges.",
                "Cheia em cerca de {left}, pelas cargas anteriores.",
                "Completa en unos {left}, según cargas anteriores.",
                "Noch etwa {left} bis voll, nach früheren Ladungen geschätzt."
            ]),
            None => {
                say!(["Since {}", "Começou {}", "Empezó {}", "Begonnen {}"], moment(since, now)?)
            }
        };
        return Some((
            say!("On the charger", "No carregador", "En el cargador", "Am Ladegerät"),
            duration(unix(now).saturating_sub(since)),
            hint,
        ));
    }
    let last = device.power.last_charge?;
    let levels = match (last.before, last.after) {
        (Some(before), Some(after)) => say!([
            ", from {before}% to {after}%",
            ", de {before}% a {after}%",
            ", del {before}% al {after}%",
            ", von {before}% auf {after}%"
        ]),
        (Some(before), None) => say!([
            ", from {before}%",
            ", a partir de {before}%",
            ", desde el {before}%",
            ", ab {before}%"
        ]),
        (None, Some(after)) => {
            say!([", up to {after}%", ", até {after}%", ", hasta el {after}%", ", bis {after}%"])
        }
        (None, None) => String::new(),
    };
    let hint = say!(
        ["Ended {}{levels}", "Terminou {}{levels}", "Terminó {}{levels}", "Beendet {}{levels}"],
        moment(last.to, now)?
    );
    Some((
        say!("Last charge", "Última carga", "Última carga", "Letzte Ladung"),
        duration(last.seconds()),
        hint,
    ))
}

/// Why nothing can be done with it.
pub fn why_unknown(device: &DeviceState) -> &'static str {
    match device.status {
        Status::InUseElsewhere => say!(
            "In use by another app",
            "Em uso por outro app",
            "En uso por otra aplicación",
            "Von einer anderen App verwendet"
        ),
        Status::Unsupported => say!(
            "Its battery cannot be read yet",
            "A bateria ainda não pode ser lida",
            "Su batería aún no se puede leer",
            "Der Akku kann noch nicht gelesen werden"
        ),
        _ => say!(
            "No battery or lights found",
            "Nenhuma bateria ou luz encontrada",
            "Sin batería ni luces",
            "Weder Akku noch Beleuchtung gefunden"
        ),
    }
}

fn on_cable() -> &'static str {
    say!("On the USB cable", "No cabo USB", "Con el cable USB", "Am USB-Kabel")
}

pub fn title(device: &DeviceState) -> &'static str {
    match device.status {
        Status::Checking => say!(
            "Checking the battery",
            "Verificando a bateria",
            "Comprobando la batería",
            "Akku wird geprüft"
        ),
        Status::Active if device.link == Link::Usb && !device.is_low() => on_cable(),
        _ if device.is_on_cable() => on_cable(),
        _ if device.is_charged() => {
            say!("Fully charged", "Carga completa", "Carga completa", "Voll geladen")
        }
        _ if device.is_charging() => say!("Charging", "Carregando", "Cargando", "Lädt"),
        Status::Active if device.is_low() => {
            say!("Low battery", "Bateria fraca", "Batería baja", "Akku schwach")
        }
        Status::Active if device.link == Link::Receiver => {
            say!("Wireless", "Sem fio", "Inalámbrico", "Kabellos")
        }
        Status::Active => say!("In use", "Em uso", "En uso", "In Gebrauch"),
        Status::Asleep => say!("Sleeping", "Em repouso", "En reposo", "Im Ruhezustand"),
        Status::Disconnected => say!("Disconnected", "Desconectado", "Desconectado", "Getrennt"),
        Status::Unavailable => say!(
            "Level not available",
            "Nível não disponível",
            "Nivel no disponible",
            "Stand nicht verfügbar"
        ),
        Status::NoReading => say!("No reading", "Sem leitura", "Sin lectura", "Kein Messwert"),
        Status::InUseElsewhere => say!(
            "In use by another app",
            "Em uso por outro app",
            "En uso por otra aplicación",
            "Von einer anderen App verwendet"
        ),
        Status::Unsupported => say!(
            "Battery not supported yet",
            "Bateria ainda sem suporte",
            "Batería aún no compatible",
            "Akku noch nicht unterstützt"
        ),
        Status::PluggedIn if device.link == Link::Inside => say!(
            "Inside the computer",
            "Dentro do computador",
            "Dentro del ordenador",
            "Im Computer"
        ),
        Status::PluggedIn => say!("Plugged in", "Conectado", "Conectado", "Angeschlossen"),
    }
}

/// What to do about a device that needs the user.
pub fn attention(device: &DeviceState) -> Option<String> {
    match () {
        () if device.is_low() => Some(say!(
            ["Charge the {}", "Carregue: {}", "Carga: {}", "Bitte laden: {}"],
            device.name
        )),
        () if device.needs_attention() => Some(say!(
            ["{} does not answer", "{} não responde", "{} no responde", "{} antwortet nicht"],
            device.name
        )),
        () => None,
    }
}

/// What it means and what to do, for the page of the device.
pub fn advice(device: &DeviceState) -> Option<&'static str> {
    Some(match device.status {
        Status::Active if device.is_low() => say!(
            "Plug in the cable to keep going.",
            "Conecte o cabo para continuar usando.",
            "Conecta el cable para seguir usándolo.",
            "Schließen Sie das Kabel an, um weiterzumachen."
        ),
        Status::PluggedIn if device.level.is_some() => {
            say!(
                "It does not share the level while on its cable. The level shown is from before.",
                "Ele não informa o nível enquanto está no cabo. O nível mostrado é anterior.",
                "No informa del nivel mientras está con el cable. El nivel mostrado es anterior.",
                "Am Kabel teilt das Gerät seinen Stand nicht mit. Der gezeigte Stand ist von vorher."
            )
        }
        Status::Asleep => say!(
            "Updates when you use the device.",
            "Atualiza quando você usa o dispositivo.",
            "Se actualiza cuando usas el dispositivo.",
            "Wird aktualisiert, wenn Sie das Gerät benutzen."
        ),
        Status::Disconnected => say!(
            "Turn the device on to reconnect.",
            "Ligue o dispositivo para reconectar.",
            "Enciende el dispositivo para reconectarlo.",
            "Schalten Sie das Gerät ein, um es wieder zu verbinden."
        ),
        Status::Unavailable if device.kind == DeviceKind::Gamepad => {
            say!(
                "Over Bluetooth, this controller shares its level only while Steam or a game uses it.",
                "Por Bluetooth, este controle só informa o nível enquanto o Steam ou um jogo o usa.",
                "Por Bluetooth, este mando solo informa del nivel mientras lo usa Steam o un juego.",
                "Über Bluetooth teilt dieser Controller seinen Stand nur mit, während Steam \
                     oder ein Spiel ihn nutzt."
            )
        }
        Status::Unavailable => say!(
            "The device answers, but does not share its level.",
            "O dispositivo responde, mas não informa o nível.",
            "El dispositivo responde, pero no informa de su nivel.",
            "Das Gerät antwortet, teilt aber seinen Stand nicht mit."
        ),
        Status::NoReading => say!(
            "The device did not answer after several tries.",
            "O dispositivo não respondeu após várias tentativas.",
            "El dispositivo no respondió tras varios intentos.",
            "Das Gerät hat nach mehreren Versuchen nicht geantwortet."
        ),
        Status::InUseElsewhere => {
            say!(
                "Another program is controlling it. Close that program to use it here.",
                "Outro programa está no controle. Feche-o para usar o dispositivo aqui.",
                "Otro programa lo está controlando. Ciérralo para usar el dispositivo aquí.",
                "Ein anderes Programm steuert es. Schließen Sie dieses Programm, um das Gerät \
                     hier zu nutzen."
            )
        }
        Status::Unsupported => say!(
            "The device was found, but its battery cannot be read yet.",
            "O dispositivo foi encontrado, mas a bateria ainda não pode ser lida.",
            "Se encontró el dispositivo, pero su batería aún no se puede leer.",
            "Das Gerät wurde gefunden, aber sein Akku kann noch nicht gelesen werden."
        ),
        _ => return None,
    })
}

/// The title of a step of the guide, and what it is about.
pub fn guide(step: Step) -> (String, &'static str) {
    match step {
        Step::Devices => (
            say!([
                "Welcome to {APP_NAME}",
                "Boas-vindas ao {APP_NAME}",
                "Te damos la bienvenida a {APP_NAME}",
                "Willkommen bei {APP_NAME}"
            ]),
            say!(
                "The batteries, lights and fans of your devices, in one place.",
                "As baterias, luzes e ventoinhas dos seus dispositivos em um só lugar.",
                "Las baterías, luces y ventiladores de tus dispositivos, en un solo lugar.",
                "Akkus, Beleuchtung und Lüfter Ihrer Geräte an einem Ort."
            ),
        ),
        Step::Look => (
            say!(
                "Choose a look",
                "Escolha um visual",
                "Elige un aspecto",
                "Wählen Sie ein Aussehen"
            )
            .into(),
            say!(
                "The window changes along with your choice.",
                "A janela muda junto com a sua escolha.",
                "La ventana cambia con tu elección.",
                "Das Fenster ändert sich mit Ihrer Auswahl."
            ),
        ),
        Step::Everyday => (
            say!("Every day", "No dia a dia", "En el día a día", "Im Alltag").into(),
            say!(
                "What happens on its own. You can change all of this in the settings.",
                "O que acontece sozinho. Você pode mudar tudo isso nas configurações.",
                "Lo que ocurre por sí solo. Puedes cambiar todo esto en los ajustes.",
                "Was von selbst geschieht. All das können Sie in den Einstellungen ändern."
            ),
        ),
    }
}

/// How many devices the guide shows, and what comes next.
pub fn found(count: usize, scanning: bool) -> (String, &'static str) {
    match (count, scanning) {
        (0, true) => (
            say!(
                "Looking for devices",
                "Procurando dispositivos",
                "Buscando dispositivos",
                "Geräte werden gesucht"
            )
            .into(),
            no_devices(),
        ),
        (0, false) => (
            say!(
                "No devices found yet",
                "Nenhum dispositivo encontrado ainda",
                "Aún no se han encontrado dispositivos",
                "Noch keine Geräte gefunden"
            )
            .into(),
            no_devices(),
        ),
        (1, _) => (
            say!(
                "1 device found",
                "1 dispositivo encontrado",
                "1 dispositivo encontrado",
                "1 Gerät gefunden"
            )
            .into(),
            say!(
                "Others appear by themselves when you connect them.",
                "Outros aparecem sozinhos quando você os conecta.",
                "Los demás aparecen solos cuando los conectas.",
                "Weitere erscheinen von selbst, wenn Sie sie verbinden."
            ),
        ),
        (n, _) => (
            say!([
                "{n} devices found",
                "{n} dispositivos encontrados",
                "{n} dispositivos encontrados",
                "{n} Geräte gefunden"
            ]),
            say!(
                "Others appear by themselves when you connect them.",
                "Outros aparecem sozinhos quando você os conecta.",
                "Los demás aparecen solos cuando los conectas.",
                "Weitere erscheinen von selbst, wenn Sie sie verbinden."
            ),
        ),
    }
}

pub fn palette(palette: Palette) -> &'static str {
    match palette {
        Palette::Graphite => say!("Graphite", "Grafite", "Grafito", "Graphit"),
        Palette::Cobalt => say!("Cobalt", "Cobalto", "Cobalto", "Kobalt"),
        Palette::Plum => say!("Plum", "Ameixa", "Ciruela", "Pflaume"),
        Palette::Moss => say!("Moss", "Musgo", "Musgo", "Moos"),
        Palette::Amber => say!("Amber", "Âmbar", "Ámbar", "Bernstein"),
        Palette::Forest => say!("Forest", "Floresta", "Bosque", "Wald"),
        Palette::Electric => {
            say!("Electric blue", "Azul elétrico", "Azul eléctrico", "Elektrischblau")
        }
        Palette::Sky => say!("Sky", "Céu", "Cielo", "Himmel"),
        Palette::Lavender => say!("Lavender", "Lavanda", "Lavanda", "Lavendel"),
        Palette::Coral => say!("Coral", "Coral", "Coral", "Koralle"),
        Palette::Sepia => say!("Sepia", "Sépia", "Sepia", "Sepia"),
        // These are names.
        Palette::Dracula => "Dracula",
        Palette::Nord => "Nord",
        Palette::Synthwave => "Synthwave",
        Palette::Coffee => say!("Coffee", "Café", "Café", "Kaffee"),
        Palette::Sakura => "Sakura",
        Palette::Ocean => say!("Ocean", "Oceano", "Océano", "Ozean"),
        Palette::Mint => say!("Mint", "Menta", "Menta", "Minze"),
        Palette::Sunset => say!("Sunset", "Pôr do sol", "Atardecer", "Sonnenuntergang"),
        Palette::Cherry => say!("Cherry", "Cereja", "Cereza", "Kirsche"),
        Palette::Tokyo => "Tokyo Night",
        Palette::Solarized => "Solarized",
        Palette::Neon => "Neon",
        Palette::Custom => say!("Your color", "Sua cor", "Tu color", "Eigene Farbe"),
    }
}

pub fn mode(mode: Mode) -> &'static str {
    match mode {
        Mode::System => {
            say!("As the system", "Como o sistema", "Como el sistema", "Wie das System")
        }
        Mode::Light => say!("Light", "Claro", "Claro", "Hell"),
        Mode::Dark => say!("Dark", "Escuro", "Oscuro", "Dunkel"),
    }
}

pub fn ground(ground: Ground) -> &'static str {
    match ground {
        Ground::Palette => say!("Of the theme", "Do tema", "Del tema", "Vom Design"),
        Ground::Neutral => say!("Neutral", "Neutro", "Neutro", "Neutral"),
        Ground::Warm => say!("Warm", "Quente", "Cálido", "Warm"),
        Ground::Cool => say!("Cool", "Frio", "Frío", "Kühl"),
        Ground::Tinted => say!("Tinted", "Colorido", "Teñido", "Getönt"),
        Ground::Contrast => {
            say!("High contrast", "Alto contraste", "Alto contraste", "Hoher Kontrast")
        }
    }
}

pub fn design(design: Design) -> (&'static str, &'static str) {
    match design {
        Design::Panel => (
            say!("Panel", "Painel", "Panel", "Panel"),
            say!(
                "Every device in one list, with a sidebar",
                "Todos os dispositivos em uma lista, com barra lateral",
                "Todos los dispositivos en una lista, con barra lateral",
                "Alle Geräte in einer Liste, mit Seitenleiste"
            ),
        ),
        Design::Stage => (
            say!("Stage", "Palco", "Escenario", "Bühne"),
            say!(
                "One device at a time, filling the window",
                "Um dispositivo por vez, ocupando a janela",
                "Un dispositivo a la vez, a toda la ventana",
                "Ein Gerät nach dem anderen, fensterfüllend"
            ),
        ),
    }
}

pub fn effect(effect: Effect) -> &'static str {
    match effect {
        Effect::Static => say!("Static", "Estático", "Estático", "Statisch"),
        Effect::Gradient => say!("Gradient", "Gradiente", "Degradado", "Verlauf"),
        Effect::Battery => {
            say!("Battery level", "Bateria", "Batería", "Akkustand")
        }
        Effect::Breathing => say!("Breathe", "Respirar", "Respirar", "Atmen"),
        Effect::Wave => say!("Wave", "Onda", "Onda", "Welle"),
        Effect::Rainbow => say!("Rainbow", "Arco-íris", "Arcoíris", "Regenbogen"),
        Effect::Sparkle => say!("Sparkle", "Brilhos", "Destellos", "Funkeln"),
        Effect::Off => say!("Off", "Desligado", "Apagado", "Aus"),
    }
}

/// What the current effect asks of this computer.
pub fn lighting_cost(lights: &Lights, lighting: Option<Lighting>) -> &'static str {
    match lighting {
        None => say!(
            "Choose one to control the lights. Until then they stay as they are.",
            "Escolha um para controlar as luzes. Até lá, elas ficam como estão.",
            "Elige uno para controlar las luces. Hasta entonces quedan como están.",
            "Wählen Sie einen Effekt, um die Beleuchtung zu steuern. Bis dahin bleibt sie, \
                     wie sie ist."
        ),
        Some(_) if lights.onboard => say!(
            "The device runs it alone. The preview is approximate.",
            "O dispositivo o executa sozinho. A prévia é aproximada.",
            "El dispositivo lo ejecuta solo. La vista previa es aproximada.",
            "Das Gerät führt ihn selbst aus. Die Vorschau ist nur ungefähr."
        ),
        Some(l) if l.effect.is_animated() => say!(
            "Animated. Up to 20 updates per second are sent.",
            "Animado. Até 20 atualizações por segundo são enviadas.",
            "Animado. Se envían hasta 20 actualizaciones por segundo.",
            "Animiert. Bis zu 20 Aktualisierungen pro Sekunde werden gesendet."
        ),
        Some(_) => say!(
            "Still. Sent once, then nothing runs.",
            "Parado. Enviado uma vez, depois nada roda.",
            "Fijo. Se envía una vez y después no se ejecuta nada.",
            "Unbewegt. Wird einmal gesendet, danach läuft nichts."
        ),
    }
}

pub fn direction(direction: Direction) -> &'static str {
    match direction {
        Direction::Right => say!("Right", "Direita", "Derecha", "Rechts"),
        Direction::Left => say!("Left", "Esquerda", "Izquierda", "Links"),
        Direction::Down => say!("Down", "Baixo", "Abajo", "Unten"),
        Direction::Up => say!("Up", "Cima", "Arriba", "Oben"),
    }
}

/// How the devices show the effect of the desk, where they cannot show it as it is.
pub fn shared_effect<'a>(
    shared: Lighting,
    devices: impl Iterator<Item = &'a DeviceState>,
) -> SharedString {
    let mut notes = Vec::new();
    let mut alone = false;
    for device in devices {
        let Some(lights) = &device.lights else { continue };
        let shown = lights.nearest(shared).effect;
        alone |= lights.onboard && shown.is_animated();
        if shown != shared.effect {
            notes.push(say!(
                [
                    "{} shows {} instead.",
                    "{} mostra {} no lugar.",
                    "{} muestra {} en su lugar.",
                    "{} zeigt stattdessen {}."
                ],
                device.name,
                effect(shown)
            ));
        } else if matches!(shown, Effect::Wave | Effect::Breathing | Effect::Sparkle)
            && lights.supported(shown).is_some_and(|s| !s.color)
        {
            notes.push(say!(
                [
                    "{} uses its own colors.",
                    "{} usa as próprias cores.",
                    "{} usa sus propios colores.",
                    "{} nutzt eigene Farben."
                ],
                device.name
            ));
        }
    }
    if alone {
        notes.push(
            say!(
                "Some devices run it alone, so they do not move in step.",
                "Alguns dispositivos o executam sozinhos, por isso não ficam sincronizados.",
                "Algunos dispositivos lo ejecutan solos, por lo que no van sincronizados.",
                "Einige Geräte führen ihn selbst aus und laufen daher nicht synchron."
            )
            .into(),
        );
    }
    if notes.is_empty() {
        notes.push(
            say!(
                "The same on every device.",
                "Igual em todos os dispositivos.",
                "Igual en todos los dispositivos.",
                "Auf allen Geräten gleich."
            )
            .into(),
        );
    }
    notes.join(" ").into()
}

pub fn profile(profile: &Profile) -> String {
    match (profile.shared, profile.own.len()) {
        (Some(l), _) => say!(
            [
                "{} on all devices",
                "{} em todos os dispositivos",
                "{} en todos los dispositivos",
                "{} auf allen Geräten"
            ],
            effect(l.effect)
        ),
        (None, 0) => say!(
            "Leaves the lights as they are",
            "Deixa as luzes como estão",
            "Deja las luces como están",
            "Lässt die Beleuchtung, wie sie ist"
        )
        .into(),
        (None, 1) => say!(
            "Lights of 1 device",
            "Luzes de 1 dispositivo",
            "Luces de 1 dispositivo",
            "Beleuchtung von 1 Gerät"
        )
        .into(),
        (None, n) => say!([
            "Lights of {n} devices",
            "Luzes de {n} dispositivos",
            "Luces de {n} dispositivos",
            "Beleuchtung von {n} Geräten"
        ]),
    }
}

/// Why the lights may not show the choice: title and what to do.
pub fn lighting_advice(device: &DeviceState, lights: &Lights) -> Option<(&'static str, String)> {
    Some(match &lights.status {
        LightStatus::InUse(program) => (
            say!(
                "Lighting unavailable, in another app",
                "Iluminação indisponível, em outro app",
                "Iluminación no disponible, en otra aplicación",
                "Beleuchtung nicht verfügbar, in anderer App"
            ),
            say!([
                "{program} is open and controls these lights. Close it and try again.",
                "{program} está aberto e controla estas luzes. Feche-o e tente de novo.",
                "{program} está abierto y controla estas luces. Ciérralo e inténtalo de nuevo.",
                "{program} ist geöffnet und steuert diese Beleuchtung. Schließen Sie es und \
                     versuchen Sie es erneut."
            ]),
        ),
        LightStatus::Failed(_) => (
            say!(
                "The lights did not change",
                "As luzes não mudaram",
                "Las luces no cambiaron",
                "Die Beleuchtung hat sich nicht geändert"
            ),
            say!(
                "The device did not accept the change.",
                "O dispositivo não aceitou a mudança.",
                "El dispositivo no aceptó el cambio.",
                "Das Gerät hat die Änderung nicht angenommen."
            )
            .into(),
        ),
        _ if matches!(device.status, Status::Disconnected | Status::Asleep) => (
            title(device),
            say!(
                "The lights change when the device is on.",
                "As luzes mudam quando o dispositivo estiver ligado.",
                "Las luces cambian cuando el dispositivo esté encendido.",
                "Die Beleuchtung ändert sich, wenn das Gerät eingeschaltet ist."
            )
            .into(),
        ),
        _ => return None,
    })
}

/// Written to follow a comma.
pub fn link(link: Link) -> &'static str {
    match link {
        Link::Receiver => {
            say!("wireless receiver", "receptor sem fio", "receptor inalámbrico", "Funkempfänger")
        }
        Link::Usb => "USB",
        Link::Bluetooth => "Bluetooth",
        Link::Inside => say!(
            "inside the computer",
            "dentro do computador",
            "dentro del ordenador",
            "im Computer"
        ),
        Link::Unknown => say!("connected", "conectado", "conectado", "verbunden"),
    }
}

pub fn kind(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Mouse => say!("Mouse", "Mouse", "Ratón", "Maus"),
        DeviceKind::Keyboard => say!("Keyboard", "Teclado", "Teclado", "Tastatur"),
        DeviceKind::Headset => say!("Headset", "Headset", "Auriculares", "Headset"),
        DeviceKind::Gamepad => say!("Controller", "Controle", "Mando", "Controller"),
        DeviceKind::Microphone => say!("Microphone", "Microfone", "Micrófono", "Mikrofon"),
        DeviceKind::Lighting => say!("Lighting", "Iluminação", "Iluminación", "Beleuchtung"),
        DeviceKind::Display => say!("Display", "Tela", "Pantalla", "Anzeige"),
        DeviceKind::Memory => say!("Memory", "Memória", "Memoria", "Speicher"),
        DeviceKind::Graphics => {
            say!("Graphics card", "Placa de vídeo", "Tarjeta gráfica", "Grafikkarte")
        }
        DeviceKind::Cooler => say!("Cooler", "Cooler", "Ventilador", "Kühler"),
        DeviceKind::Strip => say!("Light strip", "Fita de LED", "Tira de LED", "LED-Streifen"),
        DeviceKind::Other => say!("Device", "Dispositivo", "Dispositivo", "Gerät"),
    }
}

/// What the lights inside the computer need or do. `None` where there is no helper.
pub fn helper(snapshot: &Snapshot) -> Option<String> {
    let found: Vec<_> =
        snapshot.devices.iter().filter(|d| d.link == Link::Inside).map(|d| &*d.name).collect();
    Some(match &snapshot.helper {
        HelperState::Unavailable => return None,
        HelperState::Off => say!(
            "Needs a small service, which runs only while it is used. Windows asks for \
                     your permission once.",
            "Precisa de um pequeno serviço, que só roda enquanto é usado. O Windows pede \
                     sua permissão uma vez.",
            "Necesita un pequeño servicio, que solo se ejecuta mientras se usa. Windows te \
                     pide permiso una vez.",
            "Benötigt einen kleinen Dienst, der nur bei Bedarf läuft. Windows fragt einmal \
                     um Erlaubnis."
        )
        .into(),
        HelperState::Looking => say!(
            "Looking for lights.",
            "Procurando luzes.",
            "Buscando luces.",
            "Beleuchtung wird gesucht."
        )
        .into(),
        HelperState::On { pawnio } => {
            let mut text = match found.is_empty() {
                true => say!(
                    "No lights that can be used here were found.",
                    "Nenhuma luz que possa ser usada aqui foi encontrada.",
                    "No se encontraron luces que se puedan usar aquí.",
                    "Keine hier nutzbare Beleuchtung gefunden."
                )
                .into(),
                false => say!(
                    ["Found: {}.", "Encontrado: {}.", "Encontrado: {}.", "Gefunden: {}."],
                    found.join(", ")
                ),
            };
            if !pawnio {
                text += say!(
                    " Memory and some motherboards need the PawnIO driver too, from pawnio.eu.",
                    " A memória e algumas placas-mãe também precisam do driver PawnIO, de pawnio.eu.",
                    " La memoria y algunas placas base también necesitan el controlador PawnIO, de pawnio.eu.",
                    " Für Arbeitsspeicher und manche Mainboards ist auch der PawnIO-Treiber von pawnio.eu nötig."
                );
            }
            text
        }
        HelperState::InUse(program) => {
            say!([
                "{program} is open and controls these lights. Close it to use them here.",
                "{program} está aberto e controla estas luzes. Feche-o para usá-las aqui.",
                "{program} está abierto y controla estas luces. Ciérralo para usarlas aquí.",
                "{program} ist geöffnet und steuert diese Beleuchtung. Schließen Sie es, um \
                     sie hier zu nutzen."
            ])
        }
        HelperState::Outdated => say!(
            "The service is of another version and must be updated.",
            "O serviço é de outra versão e precisa ser atualizado.",
            "El servicio es de otra versión y debe actualizarse.",
            "Der Dienst hat eine andere Version und muss aktualisiert werden."
        )
        .into(),
        HelperState::Failed(_) => say!(
            "The service does not answer.",
            "O serviço não responde.",
            "El servicio no responde.",
            "Der Dienst antwortet nicht."
        )
        .into(),
    })
}

pub fn borrowed(state: &BorrowedState) -> String {
    match state {
        BorrowedState::Off => say!(
            "OpenRGB knows this device. Its controllers were not tested with this app, so \
                     leave this off if you want no risk.",
            "O OpenRGB conhece este dispositivo. Os controladores dele não foram testados \
                     com este app, então deixe desligado se não quiser riscos.",
            "OpenRGB conoce este dispositivo. Sus controladores no se han probado con esta \
                     aplicación, así que déjalo desactivado si no quieres riesgos.",
            "OpenRGB kennt dieses Gerät. Seine Controller wurden nicht mit dieser App \
                     getestet. Lassen Sie dies aus, wenn Sie kein Risiko möchten."
        )
        .into(),
        BorrowedState::Looking => say!(
            "Opening the device. This can take some seconds.",
            "Abrindo o dispositivo. Isso pode levar alguns segundos.",
            "Abriendo el dispositivo. Puede tardar unos segundos.",
            "Das Gerät wird geöffnet. Das kann einige Sekunden dauern."
        )
        .into(),
        BorrowedState::On => say!(
            "Not tested with this app. Turn it off if anything is odd.",
            "Não testado com este app. Desligue se notar algo estranho.",
            "No probado con esta aplicación. Desactívalo si notas algo raro.",
            "Nicht mit dieser App getestet. Schalten Sie es aus, wenn etwas auffällig ist."
        )
        .into(),
        BorrowedState::Silent => say!(
            "The device does not answer yet. Is it awake?",
            "O dispositivo ainda não responde. Ele está ligado?",
            "El dispositivo aún no responde. ¿Está encendido?",
            "Das Gerät antwortet noch nicht. Ist es eingeschaltet?"
        )
        .into(),
        BorrowedState::InUse(program) => {
            say!([
                "{program} is open and controls these lights. Close it to use them here.",
                "{program} está aberto e controla estas luzes. Feche-o para usá-las aqui.",
                "{program} está abierto y controla estas luces. Ciérralo para usarlas aquí.",
                "{program} ist geöffnet und steuert diese Beleuchtung. Schließen Sie es, um \
                     sie hier zu nutzen."
            ])
        }
        BorrowedState::Failed(_) => say!(
            "The controllers of OpenRGB stopped.",
            "Os controladores do OpenRGB pararam.",
            "Los controladores de OpenRGB se detuvieron.",
            "Die Controller von OpenRGB wurden beendet."
        )
        .into(),
    }
}

/// Why there are no fans to show, and what to do. `None` when they can be shown.
pub fn no_fans(helper: &HelperState) -> Option<(&'static str, String)> {
    Some(match helper {
        HelperState::On { .. } => return None,
        HelperState::Unavailable => (
            say!(
                "Fans cannot be used here",
                "As ventoinhas não podem ser usadas aqui",
                "Los ventiladores no se pueden usar aquí",
                "Lüfter können hier nicht genutzt werden"
            ),
            say!(
                "There is no service for this system yet.",
                "Ainda não há um serviço para este sistema.",
                "Aún no hay un servicio para este sistema.",
                "Für dieses System gibt es noch keinen Dienst."
            )
            .into(),
        ),
        HelperState::Off => (
            say!(
                "Fans need a small service",
                "As ventoinhas precisam de um pequeno serviço",
                "Los ventiladores necesitan un pequeño servicio",
                "Lüfter benötigen einen kleinen Dienst"
            ),
            say!(
                "It runs only while it is used. Windows asks for your permission once.",
                "Ele só roda enquanto é usado. O Windows pede sua permissão uma vez.",
                "Solo se ejecuta mientras se usa. Windows te pide permiso una vez.",
                "Er läuft nur bei Bedarf. Windows fragt einmal um Erlaubnis."
            )
            .into(),
        ),
        HelperState::Looking => (
            say!(
                "Looking for fans",
                "Procurando ventoinhas",
                "Buscando ventiladores",
                "Lüfter werden gesucht"
            ),
            say!(
                "This takes a few seconds.",
                "Isso leva alguns segundos.",
                "Tarda unos segundos.",
                "Das dauert einige Sekunden."
            )
            .into(),
        ),
        HelperState::InUse(program) => (
            say!(
                "Another program is in use",
                "Outro programa está em uso",
                "Otro programa está en uso",
                "Ein anderes Programm wird verwendet"
            ),
            say!([
                "{program} is open and may control the same parts. Close it to use this page.",
                "{program} está aberto e pode controlar as mesmas peças. Feche-o para usar \
                     esta página.",
                "{program} está abierto y puede controlar los mismos componentes. Ciérralo \
                     para usar esta página.",
                "{program} ist geöffnet und steuert möglicherweise dieselben Teile. Schließen \
                     Sie es, um diese Seite zu nutzen."
            ]),
        ),
        HelperState::Outdated => (
            say!(
                "The service must be updated",
                "O serviço precisa ser atualizado",
                "El servicio debe actualizarse",
                "Der Dienst muss aktualisiert werden"
            ),
            say!(
                "It is of another version of this program.",
                "Ele é de outra versão deste programa.",
                "Es de otra versión de este programa.",
                "Er gehört zu einer anderen Version dieses Programms."
            )
            .into(),
        ),
        HelperState::Failed(_) => (
            say!(
                "The service does not answer",
                "O serviço não responde",
                "El servicio no responde",
                "Der Dienst antwortet nicht"
            ),
            say!(
                "The computer runs all fans meanwhile.",
                "Enquanto isso, o computador controla todas as ventoinhas.",
                "Mientras tanto, el ordenador controla todos los ventiladores.",
                "Der Computer steuert inzwischen alle Lüfter."
            )
            .into(),
        ),
    })
}

pub fn fans(report: &FanReport) -> &'static str {
    let any = |state: fn(&FanState) -> bool| report.fans.iter().any(|f| state(&f.state));
    if any(|s| *s == FanState::TooHot) {
        say!(
            "Too hot: the fans run at full speed.",
            "Quente demais: as ventoinhas estão na velocidade máxima.",
            "Demasiado calor: los ventiladores van a máxima velocidad.",
            "Zu heiß: Die Lüfter laufen mit voller Drehzahl."
        )
    } else if any(|s| matches!(s, FanState::Fault(_))) {
        say!(
            "A fan needs attention.",
            "Uma ventoinha precisa de atenção.",
            "Un ventilador necesita atención.",
            "Ein Lüfter braucht Aufmerksamkeit."
        )
    } else if any(|s| *s == FanState::Controlled) {
        say!(
            "Your choices are in use.",
            "Suas escolhas estão em uso.",
            "Tus elecciones están en uso.",
            "Ihre Einstellungen sind aktiv."
        )
    } else if any(|s| *s == FanState::Auto) {
        say!(
            "The computer runs all fans. Choose one to change it.",
            "O computador controla todas as ventoinhas. Escolha uma para mudá-la.",
            "El ordenador controla todos los ventiladores. Elige uno para cambiarlo.",
            "Der Computer steuert alle Lüfter. Wählen Sie einen aus, um ihn zu ändern."
        )
    } else {
        say!(
            "The fans of this computer can only be read.",
            "As ventoinhas deste computador só podem ser lidas.",
            "Los ventiladores de este ordenador solo se pueden leer.",
            "Die Lüfter dieses Computers können nur ausgelesen werden."
        )
    }
}

/// What a fan does and why, and whether that is a problem.
pub fn fan(fan: &Fan, mode: &FanMode, sensors: &[Sensor]) -> (String, bool) {
    let text = match (fan.state, mode) {
        (FanState::ReadOnly, _) => say!(
            "Can only be read on this computer",
            "Só pode ser lida neste computador",
            "Solo se puede leer en este ordenador",
            "Kann auf diesem Computer nur ausgelesen werden"
        )
        .into(),
        (FanState::TooHot, _) => {
            return (
                say!(
                    "Full speed, because it is too hot",
                    "Velocidade máxima, porque está quente demais",
                    "Velocidad máxima, porque hace demasiado calor",
                    "Volle Drehzahl, weil es zu heiß ist"
                )
                .into(),
                true,
            );
        }
        (FanState::Fault(fault), _) => {
            let why = match fault {
                FanFault::SensorLost => say!(
                    "a temperature cannot be read. It is tried again soon",
                    "uma temperatura não pode ser lida. Haverá nova tentativa em breve",
                    "no se puede leer una temperatura. Se reintentará pronto",
                    "Eine Temperatur kann nicht gelesen werden. Es wird bald erneut versucht"
                ),
                FanFault::Stopped => say!(
                    "it stopped at that speed. Choose again to retry",
                    "ela parou nessa velocidade. Escolha de novo para tentar outra vez",
                    "se paró a esa velocidad. Elige de nuevo para reintentarlo",
                    "Er blieb bei dieser Drehzahl stehen. Wählen Sie erneut, um es noch einmal zu \
                     versuchen"
                ),
                FanFault::Changed => say!(
                    "another program changed it. Choose again to retry",
                    "outro programa a mudou. Escolha de novo para tentar outra vez",
                    "otro programa lo cambió. Elige de nuevo para reintentarlo",
                    "Ein anderes Programm hat ihn geändert. Wählen Sie erneut, um es noch einmal \
                     zu versuchen"
                ),
                FanFault::Refused => say!(
                    "it did not take the speed. Choose again to retry",
                    "ela não aceitou a velocidade. Escolha de novo para tentar outra vez",
                    "no aceptó la velocidad. Elige de nuevo para reintentarlo",
                    "Er hat die Drehzahl nicht angenommen. Wählen Sie erneut, um es noch einmal zu \
                     versuchen"
                ),
            };
            return (
                say!([
                    "Back to the computer: {why}",
                    "De volta ao computador: {why}",
                    "De vuelta al ordenador: {why}",
                    "Zurück an den Computer: {why}"
                ]),
                true,
            );
        }
        (FanState::Auto, FanMode::Auto) => {
            say!("Automatic", "Automático", "Automático", "Automatisch").into()
        }
        (FanState::Auto, _) => say!(
            "Automatic, your choice follows in a moment",
            "Automático, sua escolha vale em instantes",
            "Automático, tu elección se aplica enseguida",
            "Automatisch, Ihre Auswahl folgt gleich"
        )
        .into(),
        (FanState::Controlled, FanMode::Auto) => say!(
            "Returning to the computer",
            "Voltando ao computador",
            "Volviendo al ordenador",
            "Geht zurück an den Computer"
        )
        .into(),
        (FanState::Controlled, FanMode::Fixed(percent)) => say!([
            "Fixed at {percent}%",
            "Fixo em {percent}%",
            "Fijo al {percent}%",
            "Fest auf {percent}%"
        ]),
        (FanState::Controlled, FanMode::Curve { sensor, .. }) => {
            let name = sensors.iter().find(|s| s.id == *sensor).map_or("?", |s| &s.name);
            say!(["Curve by {name}", "Curva por {name}", "Curva según {name}", "Kurve nach {name}"])
        }
    };
    (text, false)
}

/// What the helper does whatever the choice is.
pub fn fan_limits(fan: &Fan, sensors: &[Sensor]) -> String {
    let guard = sensors.iter().find(|s| s.id == fan.guard);
    let mut text = say!(
        [
            "Never slower than {}%.",
            "Nunca abaixo de {}%.",
            "Nunca por debajo del {}%.",
            "Nie langsamer als {}%."
        ],
        fan.minimum
    );
    if let Some((name, limit)) = guard.and_then(|s| Some((&s.name, s.limit?))) {
        text += &say!([
            " Full speed from {limit} °C ({name}).",
            " Velocidade máxima a partir de {limit} °C ({name}).",
            " Velocidad máxima desde {limit} °C ({name}).",
            " Volle Drehzahl ab {limit} °C ({name})."
        ]);
    }
    if fan.guard == "cpu" {
        text += say!(
            " Leave the pump of a water cooler on automatic.",
            " Deixe a bomba do water cooler no automático.",
            " Deja la bomba de la refrigeración líquida en automático.",
            " Lassen Sie die Pumpe einer Wasserkühlung auf Automatik."
        );
    }
    text
}

/// "at 12:20" today, "Dec 22, 23:05" before.
pub fn seen(device: &DeviceState, now: &Zoned) -> Option<String> {
    moment(device.level?.read_at, now)
}

fn moment(at: u64, now: &Zoned) -> Option<String> {
    let at = Timestamp::from_second(at.try_into().ok()?).ok()?;
    let at = at.to_zoned(now.time_zone().clone());
    let time = at.strftime("%H:%M");
    if at.date() == now.date() {
        return Some(say!(["at {time}", "às {time}", "a las {time}", "um {time}"]));
    }
    let day = day(&at);
    Some(say!(["{day}, {time}", "em {day}, {time}", "el {day}, {time}", "am {day}, {time}"]))
}

/// "Dec 23".
pub fn day(at: &Zoned) -> String {
    const MONTHS: [[&str; 12]; 4] = [
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
        ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"],
        ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic"],
        [
            "Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sep.", "Okt.", "Nov.",
            "Dez.",
        ],
    ];
    let month = MONTHS[Language::current() as usize][at.month() as usize - 1];
    let day = at.day();
    say!(["{month} {day}", "{day} {month}", "{day} {month}", "{day}. {month}"])
}

/// "Wed".
pub fn weekday(at: &Zoned) -> &'static str {
    const DAYS: [[&str; 7]; 4] = [
        ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
        ["seg", "ter", "qua", "qui", "sex", "sáb", "dom"],
        ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"],
        ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"],
    ];
    DAYS[Language::current() as usize][at.weekday().to_monday_zero_offset() as usize]
}

/// With one digit behind the point, which is a comma outside of English.
pub fn decimal(number: f64) -> String {
    let text = format!("{number:.1}");
    if Language::current() == Language::English { text } else { text.replace('.', ",") }
}

/// What is known about new versions: a title and a hint.
pub fn update(update: &Update, current: &str, now: &Zoned) -> (String, String) {
    let error = update.error.as_deref();
    match (update.step, &update.found) {
        (UpdateStep::Unavailable, _) => (
            say!(
                "This copy does not update itself",
                "Esta cópia não se atualiza sozinha",
                "Esta copia no se actualiza sola",
                "Diese Kopie aktualisiert sich nicht selbst"
            )
            .into(),
            say!(
                "Only an installed one does. Every version is on the page of the project.",
                "Só uma cópia instalada faz isso. Todas as versões estão na página do projeto.",
                "Solo lo hace una instalada. Todas las versiones están en la página del proyecto.",
                "Das tut nur eine installierte. Alle Versionen finden Sie auf der Projektseite."
            )
            .into(),
        ),
        (UpdateStep::Checking, _) => (
            say!(
                "Looking for a new version",
                "Procurando uma nova versão",
                "Buscando una nueva versión",
                "Neue Version wird gesucht"
            )
            .into(),
            say!("One moment.", "Um momento.", "Un momento.", "Einen Moment.").into(),
        ),
        (UpdateStep::Downloading(_), found) => {
            let hint = found.as_ref().map(|found| format!("{APP_NAME} {}", found.version));
            (
                say!(
                    "Downloading the new version",
                    "Baixando a nova versão",
                    "Descargando la nueva versión",
                    "Neue Version wird heruntergeladen"
                )
                .into(),
                hint.unwrap_or(
                    say!("One moment.", "Um momento.", "Un momento.", "Einen Moment.").into(),
                ),
            )
        }
        (UpdateStep::Installing, _) => (
            say!(
                "Installing the new version",
                "Instalando a nova versão",
                "Instalando la nueva versión",
                "Neue Version wird installiert"
            )
            .into(),
            say!(
                "This window closes and comes back in a few seconds.",
                "Esta janela fecha e volta em alguns segundos.",
                "Esta ventana se cierra y vuelve en unos segundos.",
                "Dieses Fenster schließt sich und ist in wenigen Sekunden zurück."
            )
            .into(),
        ),
        (UpdateStep::Idle, Some(found)) => {
            let size = decimal(found.size as f64 / f64::from(1 << 20));
            let hint = say!([
                "You have {current}. The download has {size} MB.",
                "Você tem a {current}. O download tem {size} MB.",
                "Tienes la {current}. La descarga ocupa {size} MB.",
                "Sie haben {current}. Der Download ist {size} MB groß."
            ]);
            let hint = error.map(|error| format!("{error} {hint}")).unwrap_or(hint);
            (
                say!(
                    [
                        "{APP_NAME} {} is available",
                        "{APP_NAME} {} está disponível",
                        "{APP_NAME} {} está disponible",
                        "{APP_NAME} {} ist verfügbar"
                    ],
                    found.version
                ),
                hint,
            )
        }
        (UpdateStep::Idle, None) => {
            let checked = update.checked_at.and_then(|at| moment(at, now));
            match (error, checked) {
                (Some(error), _) => (
                    say!(
                        "The last search did not work",
                        "A última busca não funcionou",
                        "La última búsqueda no funcionó",
                        "Die letzte Suche hat nicht funktioniert"
                    )
                    .into(),
                    error.into(),
                ),
                (None, Some(at)) => (
                    say!(
                        "You have the newest version",
                        "Você tem a versão mais recente",
                        "Tienes la versión más reciente",
                        "Sie haben die neueste Version"
                    )
                    .into(),
                    say!([
                        "{current}, checked {at}",
                        "{current}, verificada {at}",
                        "{current}, comprobada {at}",
                        "{current}, geprüft {at}"
                    ]),
                ),
                (None, None) => (
                    say!([
                        "You have version {current}",
                        "Você tem a versão {current}",
                        "Tienes la versión {current}",
                        "Sie haben Version {current}"
                    ]),
                    say!(
                        "Not checked yet",
                        "Ainda não verificada",
                        "Aún no comprobada",
                        "Noch nicht geprüft"
                    )
                    .into(),
                ),
            }
        }
    }
}

pub fn overview(snapshot: &Snapshot) -> String {
    let attention = snapshot.devices.iter().filter(|d| d.needs_attention()).count();
    match attention {
        0 if snapshot.scanning => say!(
            "Checking your devices.",
            "Verificando seus dispositivos.",
            "Comprobando tus dispositivos.",
            "Ihre Geräte werden geprüft."
        )
        .into(),
        0 if snapshot.devices.iter().any(|d| d.status == Status::Active) => {
            say!("All good.", "Tudo certo.", "Todo bien.", "Alles in Ordnung.").into()
        }
        0 => say!(
            "No device needs attention.",
            "Nenhum dispositivo precisa de atenção.",
            "Ningún dispositivo necesita atención.",
            "Kein Gerät braucht Aufmerksamkeit."
        )
        .into(),
        1 => say!(
            "1 device needs attention.",
            "1 dispositivo precisa de atenção.",
            "1 dispositivo necesita atención.",
            "1 Gerät braucht Aufmerksamkeit."
        )
        .into(),
        n => say!([
            "{n} devices need attention.",
            "{n} dispositivos precisam de atenção.",
            "{n} dispositivos necesitan atención.",
            "{n} Geräte brauchen Aufmerksamkeit."
        ]),
    }
}

#[cfg(test)]
mod tests {
    use hub_core::{BatteryReading, Outcome, Supported};

    use super::*;

    fn device() -> DeviceState {
        DeviceState {
            id: "x".into(),
            name: "Mouse".into(),
            kind: DeviceKind::Mouse,
            link: Link::Receiver,
            status: Status::Checking,
            level: None,
            coarse: false,
            alert: Default::default(),
            lights: None,
            borrowed: None,
            power: Default::default(),
        }
    }

    fn at(text: &str) -> Zoned {
        text.parse().unwrap()
    }

    #[test]
    fn times_and_numbers_follow_the_language() {
        let now = at("2026-12-23T14:20[UTC]");
        let unix = now.timestamp().as_second() as u64;
        let mut d = device();
        d.apply(BatteryReading::fresh(Some(64), Some(false)), unix - 3 * 86_400);
        d.status = Status::Asleep;
        let said = |language: Language| {
            language.during(|| (summary(&d, &now), weekday(&now), decimal(1.5)))
        };
        assert_eq!(said(Language::English).0, "Sleeping, seen Dec 20, 14:20");
        let (summary, day, number) = said(Language::Portuguese);
        assert_eq!((&*summary, day), ("Em repouso, visto em 20 dez, 14:20", "qua"));
        assert_eq!(number, "1,5");
        assert_eq!(said(Language::Spanish).0, "En reposo, visto el 20 dic, 14:20");
        assert_eq!(said(Language::German).0, "Im Ruhezustand, gesehen am 20. Dez., 14:20");
    }

    #[test]
    fn a_short_state_begins_with_a_capital_in_every_language() {
        let fan = |state| Fan {
            id: "a".into(),
            name: "Motherboard fan 1".into(),
            rpm: None,
            percent: None,
            minimum: 30,
            guard: "cpu".into(),
            state,
        };
        let fans = vec![fan(FanState::Auto)];
        let mut report = FanReport { fans, ..Default::default() };
        let said = Language::ALL.map(|l| l.during(|| fans_now(&report, &[])));
        assert_eq!(said, ["Automatic", "Automático", "Automático", "Automatisch"]);
        Language::Portuguese.during(|| receive_fans(&mut report));
        assert_eq!(report.fans[0].name, "Ventoinha 1 (placa-mãe)");
    }

    #[test]
    fn what_needs_the_user_says_what_to_do() {
        let now = at("2026-12-23T14:20[UTC]").timestamp().as_second() as u64;
        let mut d = device();
        assert_eq!(attention(&d), None);
        d.apply(BatteryReading::fresh(Some(64), Some(false)), now);
        assert_eq!(attention(&d), None);
        d.apply(BatteryReading::fresh(Some(9), Some(false)), now);
        assert_eq!(attention(&d).as_deref(), Some("Charge the Mouse"));
        d.status = Status::NoReading;
        assert_eq!(attention(&d).as_deref(), Some("Mouse does not answer"));
    }

    #[test]
    fn the_tray_panel_is_brief() {
        let now = at("2026-12-23T14:20[UTC]");
        let unix = now.timestamp().as_second() as u64;
        let mut d = device();
        d.apply(BatteryReading::fresh(Some(64), Some(false)), unix);
        assert_eq!(brief(&d, &now), "Wireless");
        d.power.use_left = Some(38 * 3600);
        assert_eq!(brief(&d, &now), "38 h left");
        d.apply(BatteryReading::fresh(Some(64), Some(true)), unix);
        assert_eq!(brief(&d, &now), "Charging", "the time of use says nothing now");
        d.power.full_at = Some(unix + 4200);
        assert_eq!(brief(&d, &now), "Full in 1 h 10 min");
        d.status = Status::Asleep;
        assert_eq!(brief(&d, &now), "Sleeping, seen at 14:20");

        let mut low = device();
        low.apply(BatteryReading::fresh(Some(9), Some(false)), unix);
        let headline = |devices: &[&DeviceState]| {
            let devices = devices.iter().map(|d| (*d).clone()).collect();
            super::headline(&Snapshot { devices, ..Default::default() })
        };
        assert_eq!(headline(&[&low, &d]), "One needs charging");
        assert_eq!(headline(&[&low, &low]), "2 need charging");
        assert_eq!(headline(&[&d]), "No device needs attention");
    }

    #[test]
    fn the_tray_panel_names_the_lights() {
        let lighting = |effect| Lighting { effect, ..Default::default() };
        let mut d = device();
        let mut desk = Desk::default();
        assert_eq!(lights_now(&desk, std::slice::from_ref(&d)), None, "nothing has lights");
        d.lights = Some(Lights {
            effects: Vec::new(),
            onboard: false,
            zones: Vec::new(),
            lighting: Some(lighting(Effect::Static)),
            status: LightStatus::Applied,
        });
        let devices = [d];
        assert_eq!(lights_now(&desk, &devices).as_deref(), Some("Each its own"));
        desk.shared = Some(lighting(Effect::Wave));
        assert_eq!(lights_now(&desk, &devices).as_deref(), Some("Wave"));
        let (name, shared) = ("Evening".into(), desk.shared);
        desk.profiles.push(Profile { name, shared, own: Default::default() });
        assert_eq!(lights_now(&desk, &devices).as_deref(), Some("Evening"));
    }

    #[test]
    fn the_tray_panel_sums_up_the_fans() {
        let fan = |id: &str, state| Fan {
            id: id.into(),
            name: id.into(),
            rpm: Some(900),
            percent: Some(50),
            minimum: 30,
            guard: "cpu".into(),
            state,
        };
        let rule = |id: &str, mode| FanRule { id: id.into(), mode };
        let sensor = |celsius| Sensor {
            id: "cpu".into(),
            name: "Processor".into(),
            celsius,
            limit: Some(90),
        };
        let mut report = FanReport::default();
        assert_eq!(fans_now(&report, &[]), "No fans found");
        report.fans = vec![fan("a", FanState::Auto), fan("b", FanState::Auto)];
        report.sensors = vec![sensor(Some(54))];
        assert_eq!(fans_now(&report, &[]), "54 °C, automatic");
        let curve = rule("a", FanMode::curve("cpu"));
        assert_eq!(fans_now(&report, std::slice::from_ref(&curve)), "54 °C, mixed");
        assert_eq!(fans_now(&report, &[curve, rule("b", FanMode::curve("cpu"))]), "54 °C, curve");
        report.sensors = vec![sensor(None)];
        assert_eq!(fans_now(&report, &[]), "Automatic");
        report.fans[1].state = FanState::TooHot;
        assert_eq!(fans_now(&report, &[]), "Too hot");
    }

    #[test]
    fn an_old_level_always_carries_its_time() {
        let now = at("2026-12-23T14:20[UTC]");
        let mut d = device();
        assert_eq!(summary(&d, &now), "Checking the battery");
        let read = at("2026-12-23T12:20[UTC]").timestamp().as_second() as u64;
        d.apply(BatteryReading::fresh(Some(64), Some(false)), read);
        assert_eq!(summary(&d, &now), "Wireless");
        d.power.use_left = Some(7200);
        assert_eq!(summary(&d, &now), "Wireless, about 2 h left");
        assert_eq!(level(&d).unwrap(), "64%");
        d.power.use_left = None;
        d.link = Link::Usb;
        d.apply(BatteryReading::fresh(Some(64), Some(true)), read);
        assert_eq!(summary(&d, &now), "On the USB cable, charging");
        assert_eq!(level(&d).unwrap(), "USB 64%");
        d.apply(BatteryReading::fresh(Some(100), Some(true)), read);
        assert_eq!(summary(&d, &now), "On the USB cable, fully charged");
        d.link = Link::Receiver;
        d.apply(BatteryReading::fresh(Some(64), Some(false)), read);
        d.apply(BatteryReading::missing(Outcome::Asleep), read + 60);
        assert_eq!(summary(&d, &now), "Sleeping, seen at 12:20");
        d.apply(BatteryReading::missing(Outcome::Offline), read + 60);
        d.status = Status::PluggedIn;
        assert_eq!(summary(&d, &now), "On the USB cable, had 64% at 12:20");
        d.link = Link::Usb;
        assert_eq!(level(&d).unwrap(), "USB 64%");
        d.power.charging_since = Some(read + 60);
        let later = at("2026-12-23T13:21[UTC]");
        assert_eq!(summary(&d, &later), "On the USB cable, had 64% at 12:20");
        d.power.full_at = Some(read + 5460);
        assert_eq!(summary(&d, &later), "On the USB cable, full in about 30 min");
        assert_eq!(charge(&d, &later).unwrap().1, "1 h");
        d.status = Status::Disconnected;
        assert_eq!(summary(&d, &at("2026-12-24T09:00[UTC]")), "Disconnected, seen Dec 23, 12:20");
    }

    #[test]
    fn says_where_the_shared_effect_looks_different() {
        let mut board = device();
        board.name = "Board".into();
        let plain = |effect| Supported { effect, color: false, brightness: false, speed: true };
        board.lights = Some(Lights {
            effects: [Effect::Static, Effect::Breathing, Effect::Wave].map(plain).into(),
            onboard: true,
            zones: Vec::new(),
            lighting: None,
            status: LightStatus::Idle,
        });
        let say =
            |effect| shared_effect(Lighting { effect, ..Default::default() }, [&board].into_iter());
        let alone = "Some devices run it alone, so they do not move in step.";
        assert_eq!(say(Effect::Sparkle), format!("Board shows Breathe instead. {alone}"));
        assert_eq!(say(Effect::Wave), format!("Board uses its own colors. {alone}"));
        assert_eq!(say(Effect::Static), "The same on every device.");
    }

    #[test]
    fn only_a_search_that_worked_says_newest() {
        let now = at("2026-12-23T14:20[UTC]");
        let mut u = Update { step: UpdateStep::Idle, ..Default::default() };
        assert_eq!(update(&u, "0.1.0", &now).0, "You have version 0.1.0");
        u.checked_at = Some(unix(&now));
        let newest = ("You have the newest version".into(), "0.1.0, checked at 14:20".into());
        assert_eq!(update(&u, "0.1.0", &now), newest);
        u.error = Some("No connection.".into());
        assert_eq!(update(&u, "0.1.0", &now).1, "No connection.");
        let (version, notes) = ("0.2.0".into(), String::new());
        u.found = Some(hub_core::NewVersion { version, size: 7 << 20, notes });
        let (title, hint) = update(&u, "0.1.0", &now);
        assert_eq!(title, "DeskHub 0.2.0 is available");
        assert_eq!(hint, "No connection. You have 0.1.0. The download has 7.0 MB.");
        u.step = UpdateStep::Downloading(40);
        assert_eq!(update(&u, "0.1.0", &now).1, "DeskHub 0.2.0");
    }

    #[test]
    fn overview_does_not_claim_all_good_without_a_reading() {
        let mut snapshot = Snapshot { devices: vec![device()], ..Default::default() };
        assert_eq!(overview(&snapshot), "No device needs attention.");
        snapshot.devices[0].apply(BatteryReading::fresh(Some(80), None), 1);
        assert_eq!(overview(&snapshot), "All good.");
        snapshot.devices[0].apply(BatteryReading::fresh(Some(9), None), 1);
        assert_eq!(overview(&snapshot), "1 device needs attention.");
    }

    #[test]
    fn says_that_motherboards_need_the_driver_too() {
        let mut snapshot =
            Snapshot { helper: HelperState::On { pawnio: false }, ..Default::default() };
        let text = helper(&snapshot).unwrap();
        assert!(text.contains("motherboards need the PawnIO driver"), "{text}");
        snapshot.helper = HelperState::On { pawnio: true };
        assert!(!helper(&snapshot).unwrap().contains("PawnIO"));
    }

    #[test]
    fn says_what_a_fan_does_and_what_is_wrong() {
        let mut fan = Fan {
            id: "a".into(),
            name: "A".into(),
            rpm: Some(900),
            percent: Some(50),
            minimum: 30,
            guard: "cpu".into(),
            state: FanState::Controlled,
        };
        let name = "Processor".into();
        let sensors = [Sensor { id: "cpu".into(), name, celsius: Some(50), limit: Some(90) }];
        let curve = FanMode::curve("cpu");
        assert_eq!(super::fan(&fan, &curve, &sensors), ("Curve by Processor".into(), false));
        assert!(fan_limits(&fan, &sensors).contains("from 90 °C (Processor)"));
        for fault in [FanFault::SensorLost, FanFault::Stopped, FanFault::Changed, FanFault::Refused]
        {
            fan.state = FanState::Fault(fault);
            let (text, alert) = super::fan(&fan, &curve, &sensors);
            assert!(alert && text.starts_with("Back to the computer: "), "{text}");
        }
        let report = FanReport { fans: vec![fan], ..Default::default() };
        assert_eq!(fans(&report), "A fan needs attention.");
        assert!(no_fans(&HelperState::On { pawnio: true }).is_none());
    }
}
