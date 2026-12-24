//! What survives a restart: last levels, alert rules and 30 days of history.
//!
//! `devices.json` holds the first two, the lights of each device and what was learned about its
//! battery. `settings.json` holds the choices for the whole program. `desk.json` holds what
//! concerns all of them. `borrowed.json` lists the products turned on in `borrowed`. `fans.json` has
//! the fans that the user controls. `history.txt` has one line per sample:
//! `<unix seconds> <device id> <percent> <charging, 0 or 1>`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use hub_core::branding::{APP_ID, OLD_APP_ID};
use hub_core::{
    AlertRule, Desk, DeviceState, FanMode, FanRule, Lighting, Place, Profile, SAMPLE_INTERVAL,
    Sample, Settings, Status, duration, local_name, say,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::learn::Learned;
use crate::lights::Choice;
use crate::monitor::Places;

const DAY: u64 = 24 * 3600;
const KEEP: u64 = 30 * DAY;

#[derive(Debug, PartialEq, Eq)]
pub struct Alert {
    pub title: String,
    pub text: String,
}

#[derive(Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Saved {
    device: Option<DeviceState>,
    rule: Option<AlertRule>,
    /// Level of the last alert in this discharge.
    alerted: Option<u8>,
    lighting: Option<Lighting>,
    /// The device took its lighting, own or shared. Matters only when it remembers it.
    #[serde(default)]
    lighting_sent: bool,
    #[serde(default)]
    learned: Learned,
}

#[derive(Default)]
pub struct Store {
    /// `None` when nothing can be saved: the agent then works from memory.
    dir: Option<PathBuf>,
    devices: BTreeMap<String, Saved>,
    desk: Desk,
    /// Places in receivers that belong to a device known by its cable.
    places: Places,
    settings: Settings,
    /// Products whose lights the controllers of OpenRGB may control.
    borrowed: BTreeSet<String>,
    /// By fan. Those left to the computer are not here.
    fans: BTreeMap<String, FanMode>,
    last: HashMap<String, Sample>,
    pruned_at: u64,
}

impl Store {
    pub fn open(now: u64) -> Self {
        let dir = data_dir().and_then(|dir| match fs::create_dir_all(&dir) {
            Ok(()) => Some(dir),
            Err(error) => {
                eprintln!("cannot create {}: {error}", dir.display());
                None
            }
        });
        Self::open_in(dir, now)
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self::default()
    }

    fn open_in(dir: Option<PathBuf>, now: u64) -> Self {
        let mut store = Self { dir, ..Default::default() };
        let empty = |dir: &PathBuf| fs::read_dir(dir).is_ok_and(|mut files| files.next().is_none());
        let first_start = store.dir.as_ref().is_some_and(empty);
        if let Some(dir) = &store.dir {
            (store.devices, store.desk) =
                (load(&dir.join("devices.json")), load(&dir.join("desk.json")));
            store.places = load(&dir.join("places.json"));
            store.settings = load(&dir.join("settings.json"));
            store.borrowed = load(&dir.join("borrowed.json"));
            store.fans = load(&dir.join("fans.json"));
            // The helper would refuse all of them for one that makes no sense.
            store.fans.retain(|_, mode| mode.check().is_ok());
        }
        if first_start {
            // Written at once, as the folder is not empty the next time.
            store.set_settings(Settings { welcomed: false, ..store.settings });
        }
        for saved in store.devices.values_mut() {
            let old = |d: &DeviceState| d.level.is_none_or(|l| l.read_at + KEEP < now);
            saved.device = saved.device.take().filter(|d| !old(d));
        }
        store.prune(now);
        let mut last = HashMap::new();
        store.each_sample(|id, sample| {
            last.insert(id.to_owned(), sample);
        });
        store.last = last;
        store
    }

    /// Devices with a known level, as they are before anything was found.
    pub fn devices(&self) -> Vec<DeviceState> {
        let known = self.devices.values().filter_map(|s| s.device.clone());
        known.map(|d| DeviceState { status: Status::Disconnected, ..d }).collect()
    }

    /// Completes the devices with their rules, saves what is new and returns the due alerts.
    pub fn record(&mut self, devices: &mut [DeviceState], now: u64) -> Vec<Alert> {
        let before = self.devices.clone();
        let mut alerts = Vec::new();
        for device in devices {
            let saved = self.devices.get(&device.id);
            device.alert = saved.and_then(|s| s.rule).unwrap_or_default();
            let Some(level) = device.level else { continue };
            let saved = self.devices.entry(device.id.clone()).or_default();
            saved.learned.update(device, now);
            device.power = saved.learned.power(device);
            // The status is not worth a write: it is unknown again at the next start.
            let kept = DeviceState { status: Status::Disconnected, ..device.clone() };
            saved.device = Some(kept);
            alerts
                .extend(saved.check_charged(device, now).filter(|_| self.settings.notify_charged));
            if device.status != Status::Active {
                continue;
            }
            alerts.extend(saved.check(device, level.percent));
            alerts.extend(saved.check_early(device).filter(|_| self.settings.notify_early));
            let sample = Sample {
                at: level.read_at,
                percent: level.percent,
                charging: device.is_charging(),
            };
            let due = self.last.get(&device.id).is_none_or(|last| {
                let changed = (last.percent, last.charging) != (sample.percent, sample.charging);
                sample.at > last.at && (changed || sample.at - last.at >= SAMPLE_INTERVAL)
            });
            if due {
                self.append(&device.id, sample);
                self.last.insert(device.id.clone(), sample);
            }
        }
        if self.devices != before {
            self.save();
        }
        if self.pruned_at + DAY < now {
            self.prune(now);
        }
        if !self.settings.notify {
            alerts.clear();
        }
        alerts
    }

    pub fn set_alert(&mut self, id: String, rule: AlertRule, devices: &mut [DeviceState]) {
        let percent = rule.percent.clamp(AlertRule::MIN, AlertRule::MAX);
        let rule = AlertRule { percent, ..rule };
        let saved = self.devices.entry(id.clone()).or_default();
        saved.rule = Some(rule);
        saved.alerted = None;
        if let Some(device) = devices.iter_mut().find(|d| d.id == id) {
            device.alert = rule;
            // Someone changing the rule is looking at the level already.
            saved.alerted = device.level.filter(|_| device.is_low()).map(|l| l.percent);
        }
        self.save();
    }

    pub fn lighting(&self, id: &str) -> Choice {
        let saved = self.devices.get(id);
        Choice {
            lighting: self.desk.shared.or(saved.and_then(|s| s.lighting)),
            sent: saved.is_some_and(|s| s.lighting_sent),
            shared: self.desk.shared.is_some(),
        }
    }

    pub fn places(&self) -> &Places {
        &self.places
    }

    pub fn set_places(&mut self, places: &Places) {
        if self.places == *places {
            return;
        }
        self.places.clone_from(places);
        self.write("places.json", &self.places);
        for (place, id) in places {
            // What was saved before the device said what it is.
            if place != id && self.devices.contains_key(place) && !self.devices.contains_key(id) {
                self.rename(place, id);
            }
        }
    }

    fn rename(&mut self, old: &str, new: &str) {
        if let Some(mut saved) = self.devices.remove(old) {
            if let Some(device) = &mut saved.device {
                device.id = new.into();
            }
            self.devices.insert(new.into(), saved);
            self.save();
        }
        if let Some(last) = self.last.remove(old) {
            self.last.insert(new.into(), last);
        }
        let place = self.desk.places.remove(old);
        let mut moved = place.is_some();
        self.desk.places.extend(place.map(|place| (new.into(), place)));
        for profile in &mut self.desk.profiles {
            if let Some(lighting) = profile.own.remove(old) {
                profile.own.insert(new.into(), lighting);
                moved = true;
            }
        }
        if moved {
            self.save_desk();
        }
        let Some(dir) = &self.dir else { return };
        let mut history = String::new();
        self.each_sample(|id, sample| {
            history.push_str(&line(if id == old { new } else { id }, sample));
        });
        if let Err(error) = replace(&dir.join("history.txt"), history.as_bytes()) {
            eprintln!("cannot rename in the history: {error}");
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings
    }

    pub fn set_settings(&mut self, settings: Settings) {
        self.settings = settings;
        self.write("settings.json", &self.settings);
    }

    pub fn borrowed(&self) -> &BTreeSet<String> {
        &self.borrowed
    }

    pub fn set_borrowed(&mut self, products: Vec<String>, on: bool) {
        self.borrowed.retain(|known| !products.contains(known));
        if on {
            self.borrowed.extend(products);
        }
        self.write("borrowed.json", &self.borrowed);
    }

    pub fn fans(&self) -> Vec<FanRule> {
        self.fans.iter().map(|(id, mode)| FanRule { id: id.clone(), mode: mode.clone() }).collect()
    }

    pub fn set_fan(&mut self, id: String, mode: FanMode) {
        match mode {
            FanMode::Auto => self.fans.remove(&id),
            mode => self.fans.insert(id, mode),
        };
        self.write("fans.json", &self.fans);
    }

    pub fn desk(&self) -> &Desk {
        &self.desk
    }

    pub fn set_shared(&mut self, lighting: Option<Lighting>) {
        self.desk.shared = lighting;
        self.resend();
        self.save_desk();
    }

    pub fn set_place(&mut self, id: String, place: Place) {
        self.desk.places.insert(id, place);
        self.save_desk();
    }

    pub fn save_profile(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > Desk::MAX_NAME {
            return Err(say!(
                [
                    "A name has 1 to {} characters.",
                    "Um nome tem de 1 a {} caracteres.",
                    "Un nombre tiene de 1 a {} caracteres.",
                    "Ein Name hat 1 bis {} Zeichen."
                ],
                Desk::MAX_NAME
            ));
        }
        let own = self.devices.iter().filter_map(|(id, s)| Some((id.clone(), s.lighting?)));
        let profile = Profile { name: name.into(), shared: self.desk.shared, own: own.collect() };
        let profiles = &mut self.desk.profiles;
        let full = profiles.len() == Desk::MAX_PROFILES;
        match profiles.iter_mut().find(|p| p.name == name) {
            Some(old) => *old = profile,
            None if full => {
                return Err(say!(
                    [
                        "There are already {} profiles.",
                        "Já existem {} perfis.",
                        "Ya hay {} perfiles.",
                        "Es gibt bereits {} Profile."
                    ],
                    Desk::MAX_PROFILES
                ));
            }
            None => profiles.push(profile),
        }
        self.save_desk();
        Ok(())
    }

    /// Devices that the profile does not know keep their own choice.
    pub fn apply_profile(&mut self, name: &str) -> Result<(), String> {
        let profile = self.desk.profiles.iter().find(|p| p.name == name);
        let Profile { shared, own, .. } = profile
            .ok_or(say!(
                "There is no such profile.",
                "Esse perfil não existe.",
                "Ese perfil no existe.",
                "Dieses Profil gibt es nicht."
            ))?
            .clone();
        for (id, lighting) in own {
            self.devices.entry(id).or_default().lighting = Some(lighting);
        }
        self.set_shared(shared);
        Ok(())
    }

    pub fn delete_profile(&mut self, name: &str) {
        self.desk.profiles.retain(|p| p.name != name);
        self.save_desk();
    }

    /// The choice of every device is new, even where it is the same as before.
    fn resend(&mut self) {
        for saved in self.devices.values_mut() {
            saved.lighting_sent = false;
        }
        self.save();
    }

    pub fn set_lighting(&mut self, id: String, lighting: Option<Lighting>) {
        let saved = self.devices.entry(id).or_default();
        saved.lighting = lighting;
        saved.lighting_sent = false;
        self.save();
    }

    /// Does nothing when the user chose something else meanwhile.
    pub fn lighting_sent(&mut self, id: &str, lighting: Lighting) {
        let choice = self.lighting(id);
        if choice.lighting == Some(lighting) && !choice.sent {
            self.devices.entry(id.into()).or_default().lighting_sent = true;
            self.save();
        }
    }

    pub fn history(&self, id: &str) -> Vec<Sample> {
        let mut samples = Vec::new();
        self.each_sample(|other, sample| {
            if other == id {
                samples.push(sample);
            }
        });
        samples
    }

    fn save(&self) {
        self.write("devices.json", &self.devices);
    }

    fn save_desk(&self) {
        self.write("desk.json", &self.desk);
    }

    fn write(&self, name: &str, value: &impl Serialize) {
        let Some(dir) = &self.dir else { return };
        let write = || -> anyhow::Result<()> {
            Ok(replace(&dir.join(name), &serde_json::to_vec_pretty(value)?)?)
        };
        if let Err(error) = write() {
            eprintln!("cannot save {name}: {error:#}");
        }
    }

    fn append(&self, id: &str, sample: Sample) {
        let Some(dir) = &self.dir else { return };
        let written = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("history.txt"))
            .and_then(|mut file| file.write_all(line(id, sample).as_bytes()));
        if let Err(error) = written {
            eprintln!("cannot save history: {error}");
        }
    }

    fn each_sample(&self, mut f: impl FnMut(&str, Sample)) {
        let Some(dir) = &self.dir else { return };
        let Ok(file) = File::open(dir.join("history.txt")) else { return };
        // A line cut by a crash is skipped.
        for text in BufReader::new(file).split(b'\n').map_while(Result::ok) {
            if let Some((id, sample)) = std::str::from_utf8(&text).ok().and_then(parse) {
                f(id, sample);
            }
        }
    }

    fn prune(&mut self, now: u64) {
        self.pruned_at = now;
        let Some(dir) = &self.dir else { return };
        let (mut kept, mut dropped) = (String::new(), false);
        self.each_sample(|id, sample| {
            if sample.at + KEEP < now {
                dropped = true;
            } else {
                kept.push_str(&line(id, sample));
            }
        });
        if dropped && let Err(error) = replace(&dir.join("history.txt"), kept.as_bytes()) {
            eprintln!("cannot shorten the history: {error}");
        }
    }
}

impl Saved {
    fn check(&mut self, device: &DeviceState, percent: u8) -> Option<Alert> {
        let rule = device.alert;
        if !device.is_low() {
            // The margin keeps a level that wavers around the limit from alerting repeatedly.
            if device.is_charging() || percent > rule.percent.saturating_add(AlertRule::REPEAT_STEP)
            {
                self.alerted = None;
            }
            return None;
        }
        let due = match self.alerted {
            None => true,
            Some(last) => !rule.once && percent.saturating_add(AlertRule::REPEAT_STEP) <= last,
        };
        if !due {
            return None;
        }
        self.alerted = Some(percent);
        rule.notify.then(|| Alert {
            title: format!("{}: {percent}%", local_name(&device.name)),
            text: match device.power.use_left {
                Some(left) => say!(
                    [
                        "Low battery. About {} of use left.",
                        "Bateria fraca. Cerca de {} de uso restantes.",
                        "Batería baja. Quedan unos {} de uso.",
                        "Akku schwach. Noch etwa {} Nutzung."
                    ],
                    duration(left)
                ),
                None => say!(
                    "Low battery. Plug in the cable to keep going.",
                    "Bateria fraca. Conecte o cabo para continuar usando.",
                    "Batería baja. Conecta el cable para seguir usándolo.",
                    "Akku schwach. Schließen Sie das Kabel an, um weiterzumachen."
                )
                .into(),
            },
        })
    }

    /// Little time left, on a device that is not low by its own rule yet.
    fn check_early(&mut self, device: &DeviceState) -> Option<Alert> {
        let left = device.power.use_left.filter(|left| *left <= Settings::EARLY)?;
        if std::mem::replace(&mut self.learned.told_early, true) || device.is_low() {
            return None;
        }
        device.alert.notify.then(|| Alert {
            title: say!(
                [
                    "{}: about {} left",
                    "{}: cerca de {} restantes",
                    "{}: quedan unos {}",
                    "{}: noch etwa {}"
                ],
                local_name(&device.name),
                duration(left)
            ),
            text: say!(
                [
                    "At {}%, going by how you use it.",
                    "Com {}%, estimado pelo seu uso.",
                    "Al {}%, estimado según tu uso.",
                    "Bei {}%, nach Ihrer Nutzung geschätzt."
                ],
                device.level.map_or(0, |l| l.percent)
            ),
        })
    }

    fn check_charged(&mut self, device: &DeviceState, now: u64) -> Option<Alert> {
        let (took, certain) = self.learned.charged(device, now)?;
        let name = local_name(&device.name);
        let title = if certain {
            say!(
                [
                    "{} is fully charged",
                    "{}: carga completa",
                    "{}: carga completa",
                    "{} ist voll geladen"
                ],
                name
            )
        } else {
            say!(
                [
                    "{} should be fully charged",
                    "{}: a carga já deve estar completa",
                    "{}: la carga ya debería estar completa",
                    "{} sollte voll geladen sein"
                ],
                name
            )
        };
        device.alert.notify.then(|| Alert {
            title,
            text: say!(
                [
                    "It took about {}. You can unplug it.",
                    "Levou cerca de {}. Você pode desconectar.",
                    "Tardó unos {}. Puedes desconectarlo.",
                    "Es dauerte etwa {}. Sie können das Kabel abziehen."
                ],
                duration(took)
            ),
        })
    }
}

fn line(id: &str, s: Sample) -> String {
    format!("{} {id} {} {}\n", s.at, s.percent, u8::from(s.charging))
}

fn parse(line: &str) -> Option<(&str, Sample)> {
    let mut parts = line.split(' ');
    let at = parts.next()?.parse().ok()?;
    let id = parts.next()?;
    let percent = parts.next()?.parse().ok().filter(|p| *p <= 100)?;
    let charging = match parts.next()? {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    Some((id, Sample { at, percent, charging }))
}

pub fn load<T: Default + DeserializeOwned>(path: &Path) -> T {
    match fs::read(path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(value) => return value,
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                // Keep it for a look instead of overwriting it.
                let _ = fs::rename(path, path.with_extension("json.broken"));
            }
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => eprintln!("{}: {error}", path.display()),
    }
    T::default()
}

/// Writes beside the file first, so a crash never leaves half of it.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let new = path.with_extension("new");
    let mut file = File::create(&new)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(new, path)
}

/// `HUB_DATA_DIR` replaces the default, for tests and portable use.
pub fn data_dir() -> Option<PathBuf> {
    let var = |name| env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    var("HUB_DATA_DIR").or_else(|| {
        let base = if cfg!(windows) {
            var("LOCALAPPDATA")
        } else if cfg!(target_os = "macos") {
            var("HOME").map(|home| home.join("Library/Application Support"))
        } else {
            var("XDG_STATE_HOME").or_else(|| var("HOME").map(|home| home.join(".local/state")))
        };
        base.map(|base| named_dir(&base))
    })
}

/// The folder of the current name. Takes over the one of the old name, once.
fn named_dir(base: &Path) -> PathBuf {
    let (new, old) = (base.join(APP_ID), base.join(OLD_APP_ID));
    // Another program can have a folder with that name.
    let ours = ["devices.json", "desk.json"].iter().any(|name| old.join(name).is_file());
    if new.exists() || !ours {
        return new;
    }
    match fs::rename(&old, &new) {
        Ok(()) => new,
        Err(error) => {
            // The next start tries again. Until then nothing is lost.
            eprintln!("cannot move {}: {error}", old.display());
            old
        }
    }
}

#[cfg(test)]
mod tests {
    use hub_core::{BatteryReading, Design, DeviceKind, Link, Outcome, Palette};

    use super::*;

    const NOW: u64 = 1_800_000_000;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = env::temp_dir().join(format!("hub-store-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn open(&self, now: u64) -> Store {
            Store::open_in(Some(self.0.clone()), now)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn device() -> DeviceState {
        DeviceState {
            id: "1d57:fa60:mouse".into(),
            name: "Mouse".into(),
            kind: DeviceKind::Mouse,
            link: Link::Receiver,
            status: Status::Checking,
            level: None,
            coarse: false,
            alert: AlertRule::default(),
            lights: None,
            borrowed: None,
            power: Default::default(),
        }
    }

    fn feed(store: &mut Store, percent: u8, charging: bool, at: u64) -> usize {
        let mut devices = [device()];
        devices[0].apply(BatteryReading::fresh(Some(percent), Some(charging)), at);
        store.record(&mut devices, at).len()
    }

    #[test]
    fn levels_rules_and_history_survive_a_restart() {
        let dir = TempDir::new("restart");
        let mut store = dir.open(NOW);
        feed(&mut store, 64, false, NOW);
        let rule = AlertRule { percent: 30, notify: false, once: false };
        store.set_alert(device().id, rule, &mut []);

        let mut store = dir.open(NOW + 60);
        let known = store.devices();
        assert_eq!((known.len(), known[0].status), (1, Status::Disconnected));
        assert_eq!(known[0].level.unwrap().percent, 64);
        let mut devices = [device()];
        store.record(&mut devices, NOW + 60);
        assert_eq!(devices[0].alert, rule);
        // The last sample is known again, so the same level is not repeated.
        feed(&mut store, 64, false, NOW + 60);
        assert_eq!(store.history(&device().id).len(), 1);
    }

    #[test]
    fn choices_for_fans_survive_a_restart_when_they_make_sense() {
        let dir = TempDir::new("fans");
        let mut store = dir.open(NOW);
        store.set_fan("a".into(), FanMode::curve("cpu"));
        store.set_fan("b".into(), FanMode::Fixed(50));
        store.set_fan("b".into(), FanMode::Auto);
        let rules = store.fans();
        assert_eq!(rules, [FanRule { id: "a".into(), mode: FanMode::curve("cpu") }]);
        assert_eq!(dir.open(NOW).fans(), rules);
        store.set_fan("a".into(), FanMode::Fixed(200));
        assert_eq!(dir.open(NOW).fans(), []);
    }

    #[test]
    fn the_data_of_the_old_name_is_taken_over_once() {
        let base = TempDir::new("name");
        let (new, old) = (base.0.join(APP_ID), base.0.join(OLD_APP_ID));
        fs::create_dir(&old).unwrap();
        fs::write(old.join("other.txt"), "of another program").unwrap();
        assert_eq!(named_dir(&base.0), new);
        assert!(old.exists() && !new.exists());

        fs::write(old.join("devices.json"), "{}").unwrap();
        assert_eq!(named_dir(&base.0), new);
        assert!(!old.exists() && new.join("devices.json").exists());

        // Data of the new name is never replaced.
        fs::create_dir(&old).unwrap();
        fs::write(old.join("devices.json"), "old").unwrap();
        assert_eq!(named_dir(&base.0), new);
        assert_eq!(fs::read_to_string(new.join("devices.json")).unwrap(), "{}");
    }

    #[test]
    fn a_device_that_says_what_it_is_keeps_everything() {
        let dir = TempDir::new("rename");
        let mut store = dir.open(NOW);
        feed(&mut store, 64, false, NOW);
        store.set_place(device().id, Place { x: 1, y: 2 });
        store.set_places(&Places::from([(device().id, "xenta:10".into())]));
        let store = dir.open(NOW + 60);
        assert_eq!(store.devices()[0].id, "xenta:10");
        assert_eq!((store.history("xenta:10").len(), store.history(&device().id).len()), (1, 0));
        assert_eq!(store.desk().places.keys().collect::<Vec<_>>(), ["xenta:10"]);
    }

    #[test]
    fn alerts_say_how_much_use_is_left_and_can_be_silenced() {
        let mut store = Store::in_memory();
        let mut said = Vec::new();
        // 1% every 5 minutes: 100 minutes at 20%, 2 h at 24%.
        for i in 0..=30u8 {
            let mut devices = [device()];
            let at = NOW + u64::from(i) * 300;
            devices[0].apply(BatteryReading::fresh(Some(50 - i), Some(false)), at);
            said.extend(store.record(&mut devices, at));
        }
        let titles: Vec<_> = said.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(titles, ["Mouse: about 2 h left", "Mouse: 20%"]);
        assert_eq!(said[1].text, "Low battery. About 1 h 40 min of use left.");

        let mut store = Store::in_memory();
        store.set_settings(Settings { notify: false, ..Default::default() });
        assert_eq!(feed(&mut store, 5, false, NOW), 0);
    }

    #[test]
    fn the_look_is_kept_and_older_settings_get_the_default() {
        let dir = TempDir::new("look");
        fs::write(dir.0.join("settings.json"), r#"{"notify":false}"#).unwrap();
        let mut store = dir.open(NOW);
        let old = store.settings();
        assert_eq!((old.notify, old.palette), (false, Palette::Graphite));
        assert_eq!((old.design, old.tray_panel), (Design::Panel, false));
        assert_eq!(old.language, None, "follows the system");
        let new = Settings {
            palette: Palette::Plum,
            design: Design::Stage,
            tray_panel: true,
            language: Some(hub_core::Language::German),
            ..old
        };
        store.set_settings(new);
        assert_eq!(dir.open(NOW).settings(), new);
    }

    #[test]
    fn only_a_new_user_gets_the_guide_until_it_was_seen() {
        let new = TempDir::new("new");
        assert!(!new.open(NOW).settings().welcomed);
        // The window was closed before the end of the guide.
        feed(&mut new.open(NOW), 50, false, NOW);
        let mut store = new.open(NOW);
        assert!(!store.settings().welcomed);
        store.set_settings(Settings { welcomed: true, ..store.settings() });
        assert!(new.open(NOW).settings().welcomed);

        // Settings are only written when the user changes one.
        let old = TempDir::new("old");
        fs::write(old.0.join("devices.json"), "{}").unwrap();
        assert!(old.open(NOW).settings().welcomed);
        fs::write(old.0.join("settings.json"), r#"{"notify":false}"#).unwrap();
        assert!(old.open(NOW).settings().welcomed);
        // Nothing can be kept, so the guide would come back at every start.
        assert!(Store::open_in(None, NOW).settings().welcomed);
    }

    #[test]
    fn samples_changes_and_a_heartbeat_only() {
        let dir = TempDir::new("samples");
        let mut store = dir.open(NOW);
        for (percent, charging, at) in [
            (64, false, NOW),
            (64, false, NOW + 300),
            (63, false, NOW + 600),
            (63, true, NOW + 900),
            (63, true, NOW + 900 + SAMPLE_INTERVAL),
        ] {
            feed(&mut store, percent, charging, at);
        }
        let times: Vec<_> = store.history(&device().id).iter().map(|s| s.at - NOW).collect();
        assert_eq!(times, [0, 600, 900, 4500]);

        let mut asleep = [device()];
        asleep[0].apply(BatteryReading::fresh(Some(50), None), NOW + 9000);
        asleep[0].apply(BatteryReading::missing(Outcome::Asleep), NOW + 9001);
        store.record(&mut asleep, NOW + 9001);
        assert_eq!(store.history(&device().id).len(), 4, "an old level is not a new sample");
    }

    #[test]
    fn drops_old_samples_and_survives_damage() {
        let dir = TempDir::new("prune");
        let old = NOW - KEEP - 1;
        let text = format!("{old} a 50 0\n{NOW} a 40 0\nnonsense\n{NOW} a 140 0\n{NOW} b 9 1\n17");
        fs::write(dir.0.join("history.txt"), text).unwrap();
        fs::write(dir.0.join("devices.json"), "{ half").unwrap();
        let store = dir.open(NOW);
        assert_eq!(store.history("a"), [Sample { at: NOW, percent: 40, charging: false }]);
        assert_eq!(store.history("b").len(), 1);
        assert!(!fs::read_to_string(dir.0.join("history.txt")).unwrap().contains(&old.to_string()));
        assert!(dir.0.join("devices.json.broken").exists());
    }

    #[test]
    fn alerts_once_per_discharge() {
        let mut store = Store::in_memory();
        let levels = [(25, false), (20, false), (19, false), (21, false), (20, false), (8, false)];
        let alerts: Vec<_> = levels.iter().map(|&(p, c)| feed(&mut store, p, c, NOW)).collect();
        assert_eq!(alerts, [0, 1, 0, 0, 0, 0]);
        assert_eq!(feed(&mut store, 9, true, NOW), 0);
        assert_eq!(feed(&mut store, 15, false, NOW), 1, "charging starts a new discharge");
    }

    #[test]
    fn follows_the_rule_of_the_device() {
        let mut store = Store::in_memory();
        let rule = AlertRule { percent: 30, notify: true, once: false };
        store.set_alert(device().id, rule, &mut []);
        let mut run = |levels: &[u8]| -> Vec<_> {
            levels.iter().map(|&p| feed(&mut store, p, false, NOW)).collect()
        };
        assert_eq!(run(&[31, 30, 28, 25, 24, 20]), [0, 1, 0, 1, 0, 1]);
        store.set_alert(device().id, AlertRule { notify: false, ..rule }, &mut []);
        assert_eq!(feed(&mut store, 10, false, NOW), 0);
    }

    #[test]
    fn changing_the_rule_does_not_alert_about_the_level_on_screen() {
        let mut store = Store::in_memory();
        let mut devices = [device()];
        devices[0].apply(BatteryReading::fresh(Some(40), Some(false)), NOW);
        store.record(&mut devices, NOW);
        let rule = AlertRule { percent: 90, ..Default::default() };
        store.set_alert(device().id, rule, &mut devices);
        assert_eq!(devices[0].alert.percent, AlertRule::MAX);
        assert!(devices[0].is_low());
        assert_eq!(store.record(&mut devices, NOW), []);
    }

    #[test]
    fn a_light_choice_is_pending_until_the_device_took_that_same_one() {
        let mut store = Store::in_memory();
        assert_eq!(store.lighting("x"), Choice::default());
        let (blue, off) =
            (Lighting::default(), Lighting { effect: hub_core::Effect::Off, ..Default::default() });
        store.set_lighting("x".into(), Some(blue));
        store.set_lighting("x".into(), Some(off));
        store.lighting_sent("x", blue);
        assert_eq!(store.lighting("x"), Choice { lighting: Some(off), ..Default::default() });
        store.lighting_sent("x", off);
        assert!(store.lighting("x").sent);
        store.set_lighting("x".into(), Some(off));
        assert!(!store.lighting("x").sent, "choosing it again sends it again");
    }

    #[test]
    fn the_shared_effect_covers_the_own_choices_and_gives_them_back() {
        let dir = TempDir::new("desk");
        let mut store = dir.open(NOW);
        let own = Lighting::default();
        let shared = Lighting { effect: hub_core::Effect::Wave, ..own };
        store.set_lighting("a".into(), Some(own));
        store.lighting_sent("a", own);
        store.set_shared(Some(shared));
        for id in ["a", "new"] {
            let pending = Choice { lighting: Some(shared), sent: false, shared: true };
            assert_eq!(store.lighting(id), pending);
            store.lighting_sent(id, shared);
        }
        store.set_place("a".into(), Place { x: 5, y: 6 });

        let mut store = dir.open(NOW);
        assert!(store.lighting("a").sent && store.lighting("new").sent, "nothing to write again");
        assert_eq!(store.desk().places["a"], Place { x: 5, y: 6 });
        store.set_shared(None);
        assert_eq!(store.lighting("a"), Choice { lighting: Some(own), ..Default::default() });
        assert_eq!(store.lighting("new").lighting, None);
    }

    #[test]
    fn profiles_bring_back_the_lights_they_saw() {
        let mut store = Store::in_memory();
        let (blue, dim) = (Lighting::default(), Lighting { brightness: 10, ..Default::default() });
        store.set_lighting("a".into(), Some(blue));
        store.save_profile("  Trabalho à noite ").unwrap();
        store.set_lighting("a".into(), Some(dim));
        store.set_lighting("b".into(), Some(dim));
        store.set_shared(Some(dim));
        store.save_profile("All").unwrap();

        store.apply_profile("Trabalho à noite").unwrap();
        assert_eq!(store.desk().shared, None);
        assert_eq!(store.lighting("a").lighting, Some(blue));
        assert_eq!(store.lighting("b").lighting, Some(dim), "the profile does not know it");
        store.apply_profile("All").unwrap();
        assert!(store.lighting("a").shared);

        store.save_profile("All").unwrap();
        assert_eq!(store.desk().profiles.len(), 2, "the same name replaces it");
        store.delete_profile("All");
        assert!(store.apply_profile("All").is_err());
        assert!(store.save_profile(" ").is_err() && store.save_profile(&"x".repeat(41)).is_err());
        for i in 0..Desk::MAX_PROFILES - 1 {
            store.save_profile(&i.to_string()).unwrap();
        }
        assert!(store.save_profile("one more").is_err());
    }
}
