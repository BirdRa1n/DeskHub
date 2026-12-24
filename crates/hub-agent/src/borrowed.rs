//! USB devices that only the controllers of OpenRGB know. They run in `hub-usb-lights`, which is
//! started once the user turned one of these devices on: merely looking at a device already sends
//! commands to it, and nobody tested them all.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use anyhow::Result;
use hub_core::{BorrowedState, Bus, HidInfo, Lighting, Part, Rgb};
use hub_ipc::usb::{Request, Response, part_id};

use crate::programs;

/// Vendor and product.
pub type Product = (u16, u16);

/// How often to look for a device that did not answer, such as one that sleeps.
const LATE: Duration = Duration::from_secs(30);
/// How often to see whether a program that uses the same lights was closed.
const AGAIN: Duration = Duration::from_secs(60);

struct Known {
    interface: Option<i32>,
    usage_page: Option<u16>,
    usage: Option<u16>,
    bus: Option<i32>,
    name: &'static str,
}

/// Written by a test of `hub-usb-lights`.
static KNOWN: LazyLock<HashMap<Product, Vec<Known>>> = LazyLock::new(|| {
    let mut known: HashMap<_, Vec<_>> = HashMap::new();
    let lines = include_str!("../data/openrgb-usb.tsv").lines().filter(|l| !l.starts_with('#'));
    for line in lines {
        let fields: Vec<_> = line.split('\t').collect();
        let [vid, pid, interface, page, usage, bus, name] = fields[..] else {
            panic!("a line of the list is broken: {line}");
        };
        let hex = |text| u16::from_str_radix(text, 16).ok();
        let rule = Known {
            interface: interface.parse().ok(),
            usage_page: hex(page),
            usage: hex(usage),
            bus: bus.parse().ok(),
            name,
        };
        known.entry((hex(vid).unwrap(), hex(pid).unwrap())).or_default().push(rule);
    }
    known
});

/// The name that OpenRGB gives to the device, if its controllers know this collection.
pub fn name(info: &HidInfo) -> Option<&'static str> {
    let bus = match info.bus {
        Bus::Usb => 1,
        Bus::Bluetooth => 2,
        Bus::Other => 0,
    };
    let fits = |known: &&Known| {
        known.interface.is_none_or(|i| i == info.interface)
            && known.usage_page.is_none_or(|p| p == info.usage_page)
            && known.usage.is_none_or(|u| u == info.usage)
            && known.bus.is_none_or(|b| b == bus)
    };
    KNOWN.get(&(info.vid, info.pid))?.iter().find(fits).map(|known| known.name)
}

pub fn text((vid, pid): Product) -> String {
    format!("{vid:04x}:{pid:04x}")
}

pub fn is_borrowed(part: &Part) -> bool {
    part.id.starts_with("usb:")
}

/// Products, each with the paths of its collections. Other paths mean that it was
/// connected again.
pub type Present = BTreeMap<Product, Vec<String>>;

#[derive(Debug)]
pub enum Ask {
    /// These are connected.
    Present(Present),
    /// The user allowed these, as `1234:abcd`.
    Allow(BTreeSet<String>),
    /// Start again what failed.
    Retry,
    /// This run ended by itself.
    Ended(u64),
}

/// What became of the wanted products.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Counts the starts. After each one the lights must be sent again.
    pub run: u64,
    pub states: BTreeMap<Product, BorrowedState>,
    pub parts: Vec<Part>,
}

impl Outcome {
    /// For all products of one device: the one that works, or else the first with news.
    pub fn state(&self, products: &[String]) -> BorrowedState {
        let states = || {
            let of = |p: &String| self.states.iter().find(|((v, i), _)| *p == text((*v, *i)));
            products.iter().filter_map(of).map(|(_, state)| state)
        };
        let working = states().find(|s| **s == BorrowedState::On);
        let news = states().find(|s| **s != BorrowedState::Silent);
        working.or(news).or(states().next()).cloned().unwrap_or_default()
    }

    fn all(run: u64, wanted: &Present, state: &BorrowedState) -> Self {
        let states = wanted.keys().map(|&product| (product, state.clone())).collect();
        Self { run, states, parts: Vec::new() }
    }

    fn found(run: u64, wanted: &Present, parts: Vec<Part>) -> Self {
        let state = |&(vid, pid): &Product| match parts.iter().any(|p| p.id == part_id(vid, pid)) {
            true => BorrowedState::On,
            false => BorrowedState::Silent,
        };
        let states = wanted.keys().map(|product| (*product, state(product))).collect();
        Self { run, states, parts }
    }

    fn is_complete(&self) -> bool {
        self.states.values().all(|state| *state == BorrowedState::On)
    }
}

/// Keeps the process as it is needed until nobody asks any more.
pub fn run(asks: &Receiver<Ask>, own: &Sender<Ask>, report: &dyn Fn(Outcome)) {
    let (mut present, mut allowed) = (Present::new(), BTreeSet::new());
    let mut wanted = Present::new();
    let mut run = 0;
    // When to look again without being asked, and whether that needs a new process.
    let mut wait: Option<(Duration, bool)> = None;
    loop {
        let ask = match wait {
            Some((time, _)) => asks.recv_timeout(time),
            None => asks.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let start = match ask {
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => wait.is_some_and(|(_, start)| start),
            Ok(ask @ (Ask::Present(_) | Ask::Allow(_))) => {
                match ask {
                    Ask::Present(new) => present = new,
                    Ask::Allow(new) => allowed = new,
                    _ => unreachable!(),
                }
                let mut new = present.clone();
                new.retain(|&product, _| allowed.contains(&text(product)));
                if new == wanted {
                    continue;
                }
                wanted = new;
                true
            }
            Ok(Ask::Retry) if process::is_running() || wanted.is_empty() => continue,
            Ok(Ask::Retry) => true,
            Ok(Ask::Ended(ended)) if ended == run => {
                process::stop();
                let failed = BorrowedState::Failed("it ended unexpectedly".into());
                report(Outcome::all(run, &wanted, &failed));
                // It could end again and again.
                wait = None;
                continue;
            }
            Ok(Ask::Ended(_)) => continue,
        };
        wait = None;
        if start {
            process::stop();
            run += 1;
            if wanted.is_empty() {
                report(Outcome { run, ..Default::default() });
                continue;
            }
            if let Some(program) = programs::rival(&[]) {
                report(Outcome::all(run, &wanted, &BorrowedState::InUse(program)));
                wait = Some((AGAIN, true));
                continue;
            }
            report(Outcome::all(run, &wanted, &BorrowedState::Looking));
        }
        let products = wanted.keys().copied().collect();
        let answer = match start {
            true => process::start(run, own.clone())
                .and_then(|()| process::call(&Request::Find { products })),
            false => process::call(&Request::Parts),
        };
        let outcome = match answer {
            Ok(Response::Parts { parts, .. }) => Outcome::found(run, &wanted, parts),
            Ok(other) => Outcome::all(run, &wanted, &BorrowedState::Failed(format!("{other:?}"))),
            Err(error) => {
                eprintln!("the controllers of OpenRGB: {error:#}");
                process::stop();
                Outcome::all(run, &wanted, &BorrowedState::Failed(format!("{error:#}")))
            }
        };
        if process::is_running() && !outcome.is_complete() {
            wait = Some((LATE, false));
        }
        report(outcome);
    }
}

pub fn apply(id: &str, lighting: &Lighting) -> Result<()> {
    process::call(&Request::Apply { id: id.into(), lighting: *lighting }).map(drop)
}

pub fn show(id: &str, colors: &[Rgb]) -> Result<()> {
    process::call(&Request::Show { id: id.into(), colors: colors.into() }).map(drop)
}

mod process {
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::Mutex;
    use std::sync::mpsc;
    use std::thread;

    use anyhow::{Context, bail};

    use super::*;

    /// Some controllers wait for seconds while they open a device.
    const PATIENCE: Duration = Duration::from_secs(60);

    struct Process {
        child: Child,
        input: ChildStdin,
        answers: Receiver<Result<Response>>,
    }

    impl Drop for Process {
        fn drop(&mut self) {
            // It has nothing to save.
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    static PROCESS: Mutex<Option<Process>> = Mutex::new(None);

    pub fn is_running() -> bool {
        PROCESS.lock().unwrap().is_some()
    }

    pub fn stop() {
        *PROCESS.lock().unwrap() = None;
    }

    pub fn start(run: u64, events: Sender<Ask>) -> Result<()> {
        let file = format!("hub-usb-lights{}", std::env::consts::EXE_SUFFIX);
        let mut child = Command::new(std::env::current_exe()?.with_file_name(file))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("hub-usb-lights does not start")?;
        let input = child.stdin.take().context("no input")?;
        let mut output = child.stdout.take().context("no output")?;
        let (answer, answers) = mpsc::channel();
        *PROCESS.lock().unwrap() = Some(Process { child, input, answers });
        // On its own thread, because reading from a pipe has no time limit.
        thread::Builder::new().name("usb lights answers".into()).spawn(move || {
            loop {
                let response = hub_ipc::receive(&mut output);
                let ended = response.is_err();
                if answer.send(response).is_err() || ended {
                    let _ = events.send(Ask::Ended(run));
                    return;
                }
            }
        })?;
        Ok(())
    }

    pub fn call(request: &Request) -> Result<Response> {
        let mut process = PROCESS.lock().unwrap();
        let running = process.as_mut().context("the controllers of OpenRGB do not run")?;
        let answer = hub_ipc::send(&mut running.input, request).and_then(|()| {
            running.answers.recv_timeout(PATIENCE).context("the device does not answer")?
        });
        match answer {
            Ok(Response::Error(error)) => bail!(error),
            Ok(answer) => Ok(answer),
            Err(error) => {
                // A late answer would be taken for the next one.
                *process = None;
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(vid: u16, pid: u16, interface: i32, usage_page: u16, usage: u16) -> HidInfo {
        let bus = Bus::Usb;
        HidInfo { vid, pid, bus, interface, usage_page, usage, ..Default::default() }
    }

    #[test]
    fn the_whole_list_can_be_read() {
        assert!(KNOWN.len() > 1000);
        assert!(KNOWN.values().flatten().all(|known| !known.name.is_empty()));
    }

    #[test]
    fn knows_a_device_only_by_the_right_collection() {
        let ((vid, pid), known) = KNOWN
            .iter()
            .find_map(|(product, all)| {
                let known = all.iter().find(|k| k.usage_page.is_some() && k.usage.is_some())?;
                (all.len() == 1).then_some((*product, known))
            })
            .unwrap();
        let (page, usage) = (known.usage_page.unwrap(), known.usage.unwrap());
        let right = info(vid, pid, known.interface.unwrap_or(0), page, usage);
        assert_eq!(name(&right), Some(known.name));
        assert_eq!(name(&HidInfo { usage_page: page ^ 1, ..right.clone() }), None);
        assert_eq!(name(&HidInfo { vid: 0xAA88, pid: 0x8666, ..right }), None);
    }

    #[test]
    fn tells_what_was_found() {
        let wanted = Present::from([((1, 2), Vec::new()), ((1, 3), Vec::new())]);
        let part = Part {
            id: part_id(1, 2),
            name: "Mouse".into(),
            kind: hub_core::DeviceKind::Mouse,
            effects: Vec::new(),
            zones: Vec::new(),
            remembers: false,
            streams: true,
        };
        assert!(is_borrowed(&part));
        let outcome = Outcome::found(1, &wanted, vec![part]);
        assert_eq!(outcome.states[&(1, 2)], BorrowedState::On);
        assert_eq!(outcome.states[&(1, 3)], BorrowedState::Silent);
        assert!(!outcome.is_complete());
        let state = |products: &[&str]| {
            outcome.state(&products.iter().map(|p| p.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(state(&["0001:0003", "0001:0002"]), BorrowedState::On);
        assert_eq!(state(&["0001:0003"]), BorrowedState::Silent);
        assert_eq!(state(&["0001:0004"]), BorrowedState::Off);
    }
}
