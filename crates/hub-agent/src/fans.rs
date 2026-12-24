//! Repeats the choices for the fans to the helper, which gives the fans back to the computer when
//! it hears nothing. Without a choice this does nothing at all.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use hub_core::{FanMode, FanReport, FanRule, HelperState};

use crate::{inside, programs};

/// Well within the time that the helper waits.
const REPEAT: Duration = Duration::from_secs(10);
/// After several failures in a row.
const SELDOM: Duration = Duration::from_secs(60);

/// Control the fans of the motherboard too. Tools for graphics cards are not here, as some come
/// with the card and always run: the helper notices when they change a fan.
const RIVALS: &[(&str, &str)] =
    &[("FanControl", "Fan Control"), ("ArgusMonitor", "Argus Monitor"), ("speedfan", "SpeedFan")];

pub enum Command {
    /// Another choice, or the computer is back from sleep.
    Changed,
    /// Answers when the fans are back with the computer.
    Quit(Sender<()>),
}

/// Everything as it is now, for someone who looks.
pub fn look() -> (HelperState, FanReport) {
    match programs::rival(RIVALS) {
        Some(name) => (HelperState::InUse(name), FanReport::default()),
        None => inside::fans(None),
    }
}

pub fn run(commands: &Receiver<Command>, rules: impl Fn() -> Vec<FanRule>) {
    let mut keeper = Keeper::default();
    loop {
        let wait = keeper.step(&rules(), || programs::rival(RIVALS), |r| inside::fans(Some(r)).0);
        let command = match wait {
            Some(wait) => commands.recv_timeout(wait),
            None => commands.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match command {
            Ok(Command::Changed) | Err(RecvTimeoutError::Timeout) => {}
            Ok(Command::Quit(done)) => {
                if keeper.controls {
                    inside::release_fans();
                }
                let _ = done.send(());
                return;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[derive(Default)]
struct Keeper {
    /// The helper follows rules from here.
    controls: bool,
    misses: u8,
}

impl Keeper {
    /// Sends what is due, and tells when to come back.
    fn step(
        &mut self,
        rules: &[FanRule],
        rival: impl Fn() -> Option<String>,
        send: impl Fn(&[FanRule]) -> HelperState,
    ) -> Option<Duration> {
        let wanted = rules.iter().any(|r| r.mode != FanMode::Auto);
        let free = wanted && rival().is_none();
        if free {
            // Also when it fails, as the helper may have got them.
            self.controls = true;
            match send(rules) {
                HelperState::On { .. } => self.misses = 0,
                state => {
                    eprintln!("fans: {state:?}");
                    self.misses = self.misses.saturating_add(1);
                }
            }
        } else if self.controls {
            // Tried once. If the helper does not get it, it notices the silence.
            self.controls = false;
            self.misses = 0;
            send(&[]);
        }
        wanted.then_some(if self.misses < 3 { REPEAT } else { SELDOM })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    const ON: HelperState = HelperState::On { pawnio: true };

    #[test]
    fn repeats_the_rules_and_ends_them_once() {
        let sent = RefCell::new(Vec::new());
        let send = |rules: &[FanRule]| {
            sent.borrow_mut().push(rules.len());
            ON
        };
        let mut keeper = Keeper::default();
        assert_eq!(keeper.step(&[], || None, send), None);
        assert!(sent.borrow().is_empty(), "the helper is not even started");
        let rules = [FanRule { id: "a".into(), mode: FanMode::Fixed(50) }];
        assert_eq!(keeper.step(&rules, || None, send), Some(REPEAT));
        assert_eq!(keeper.step(&rules, || None, send), Some(REPEAT));
        assert_eq!(keeper.step(&[], || None, send), None);
        assert_eq!(keeper.step(&[], || None, send), None);
        assert_eq!(*sent.borrow(), [1, 1, 0]);
    }

    #[test]
    fn makes_way_for_another_program() {
        let sent = RefCell::new(Vec::new());
        let send = |rules: &[FanRule]| {
            sent.borrow_mut().push(rules.len());
            ON
        };
        let rules = [FanRule { id: "a".into(), mode: FanMode::Fixed(50) }];
        let mut keeper = Keeper::default();
        keeper.step(&rules, || None, send);
        let rival = || Some("OpenRGB".to_owned());
        assert_eq!(keeper.step(&rules, rival, send), Some(REPEAT), "looks whether it was closed");
        keeper.step(&rules, rival, send);
        keeper.step(&rules, || None, send);
        assert_eq!(*sent.borrow(), [1, 0, 1]);
    }

    #[test]
    fn tries_seldom_when_the_helper_fails() {
        let rules = [FanRule { id: "a".into(), mode: FanMode::Fixed(50) }];
        let mut keeper = Keeper::default();
        let waits = [(); 4].map(|()| keeper.step(&rules, || None, |_| HelperState::Off));
        assert_eq!(waits, [REPEAT, REPEAT, SELDOM, SELDOM].map(Some));
        assert_eq!(keeper.step(&rules, || None, |_| ON), Some(REPEAT));
    }
}
