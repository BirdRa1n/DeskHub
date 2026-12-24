//! The thread that owns the fans. `hub_fans::control` decides what it does with them.

use std::process;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use hub_core::FanRule;
use hub_fans::control::{Controller, TICK};
use hub_ipc::helper::Response;

/// The thread is stuck when it says nothing for this long while it has a fan.
const STUCK: Duration = Duration::from_secs(20);
/// Windows does not wait much longer before it sleeps or ends the service.
const HURRY: Duration = Duration::from_secs(4);

enum Job {
    Report(Sender<Response>),
    Control(Vec<FanRule>, Sender<Response>),
    /// Whether all fans are back with the computer.
    Sleep(Sender<bool>),
    Stop(Sender<bool>),
}

struct Pulse {
    at: Instant,
    /// It has a fan, or owes one.
    busy: bool,
    asked: Option<Instant>,
}

/// Reaches the thread from any other.
#[derive(Clone)]
pub struct Fans {
    jobs: Arc<Mutex<Sender<Job>>>,
    pulse: Arc<Mutex<Pulse>>,
}

pub fn start() -> Fans {
    let (jobs, inbox) = mpsc::channel();
    let pulse = Pulse { at: Instant::now(), busy: false, asked: None };
    let pulse = Arc::new(Mutex::new(pulse));
    let own = pulse.clone();
    thread::spawn(move || run(&inbox, &own, hub_fans::open));
    let watched = pulse.clone();
    thread::spawn(move || {
        loop {
            thread::sleep(STUCK / 4);
            let pulse = watched.lock().unwrap();
            if is_stuck(&pulse, Instant::now()) {
                // Windows starts the service again, and that run gives the fans back.
                process::abort();
            }
        }
    });
    Fans { jobs: Arc::new(Mutex::new(jobs)), pulse }
}

fn is_stuck(pulse: &Pulse, now: Instant) -> bool {
    pulse.busy && now.saturating_duration_since(pulse.at) > STUCK
}

/// Opens the hardware at once, as an earlier run may have left a fan behind.
fn run(jobs: &Receiver<Job>, pulse: &Mutex<Pulse>, open: impl FnOnce() -> Controller) {
    let mut fans = open();
    loop {
        {
            let mut pulse = pulse.lock().unwrap();
            (pulse.at, pulse.busy) = (Instant::now(), fans.is_busy());
        }
        let job = match fans.is_busy() {
            true => jobs.recv_timeout(TICK),
            false => jobs.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        // The one who asked may be gone.
        match job {
            Ok(Job::Report(reply)) => {
                let _ = reply.send(describe(&mut fans));
            }
            Ok(Job::Control(rules, reply)) => {
                let answer = match fans.control(&rules, Instant::now()) {
                    Ok(()) => describe(&mut fans),
                    Err(error) => Response::Error(error.into()),
                };
                let _ = reply.send(answer);
            }
            Ok(Job::Sleep(reply)) => {
                let _ = reply.send(fans.sleep(Instant::now()));
            }
            Ok(Job::Stop(reply)) => {
                let _ = reply.send(fans.release_all());
                return;
            }
            Err(RecvTimeoutError::Timeout) => fans.tick(Instant::now()),
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn describe(fans: &mut Controller) -> Response {
    Response::Fans { report: fans.report(), pawnio: hub_fans::has_pawnio() }
}

impl Fans {
    fn ask<T>(&self, job: impl FnOnce(Sender<T>) -> Job, wait: Duration) -> Option<T> {
        let (reply, answer) = mpsc::channel();
        self.jobs.lock().unwrap().send(job(reply)).ok()?;
        answer.recv_timeout(wait).ok()
    }

    fn request(&self, job: impl FnOnce(Sender<Response>) -> Job) -> Response {
        self.pulse.lock().unwrap().asked = Some(Instant::now());
        // The first search can wait for the one for lights.
        let answer = self.ask(job, Duration::from_secs(90));
        answer.unwrap_or_else(|| Response::Error("the fans do not answer".into()))
    }

    pub fn report(&self) -> Response {
        self.request(Job::Report)
    }

    pub fn control(&self, rules: Vec<FanRule>) -> Response {
        self.request(|reply| Job::Control(rules, reply))
    }

    /// Someone asked for them lately, or they are being controlled.
    pub fn used_within(&self, time: Duration) -> bool {
        let pulse = self.pulse.lock().unwrap();
        pulse.busy || pulse.asked.is_some_and(|at| at.elapsed() < time)
    }

    /// Gives every fan back before the computer sleeps.
    pub fn sleep(&self) {
        self.ask(Job::Sleep, HURRY);
    }

    /// Whether every fan is back with the computer.
    pub fn stop(&self) -> bool {
        // Without a fan there is nothing to wait for, such as a search that just began.
        self.ask(Job::Stop, HURRY).unwrap_or(!self.pulse.lock().unwrap().busy)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use anyhow::Result;
    use hub_core::{FanMode, FanReport};
    use hub_fans::control::{Bank, FanInfo, SensorInfo, Speed};

    use super::*;

    struct Simple(Arc<AtomicBool>);

    impl Bank for Simple {
        fn fans(&self) -> Vec<FanInfo> {
            let (id, name, guard) = ("fan".into(), "Fan".into(), "cpu".into());
            vec![FanInfo { id, name, minimum: 30, guard, writable: true }]
        }
        fn sensors(&self) -> Vec<SensorInfo> {
            vec![SensorInfo { id: "cpu".into(), name: "CPU".into(), limit: Some(90) }]
        }
        fn celsius(&mut self, _: usize) -> Option<f32> {
            Some(50.)
        }
        fn speed(&mut self, _: usize) -> Result<Speed> {
            Ok(Speed { rpm: Some(900), percent: Some(50) })
        }
        fn set(&mut self, _: usize, _: u8) -> Result<()> {
            self.0.store(true, Ordering::Relaxed);
            Ok(())
        }
        fn holds(&mut self, _: usize) -> Result<bool> {
            Ok(true)
        }
        fn release(&mut self, _: usize) -> Result<()> {
            self.0.store(false, Ordering::Relaxed);
            Ok(())
        }
    }

    fn start_with(taken: &Arc<AtomicBool>) -> Fans {
        let (jobs, inbox) = mpsc::channel();
        let pulse = Pulse { at: Instant::now(), busy: false, asked: None };
        let pulse = Arc::new(Mutex::new(pulse));
        let (own, taken) = (pulse.clone(), taken.clone());
        thread::spawn(move || {
            let open =
                || Controller::new(vec![Box::new(Simple(taken))], Vec::new(), Instant::now());
            run(&inbox, &own, open);
        });
        Fans { jobs: Arc::new(Mutex::new(jobs)), pulse }
    }

    #[test]
    fn stays_while_it_has_a_fan_and_gives_it_back_at_the_end() {
        let taken = Arc::new(AtomicBool::new(false));
        let fans = start_with(&taken);
        assert!(!fans.used_within(Duration::ZERO));
        let rules = vec![FanRule { id: "fan".into(), mode: FanMode::Fixed(50) }];
        assert!(matches!(fans.control(rules), Response::Fans { .. }));
        assert!(taken.load(Ordering::Relaxed));
        // The thread notes it right after the answer.
        assert!(matches!(fans.report(), Response::Fans { .. }));
        assert!(fans.used_within(Duration::ZERO), "or the service would end");
        assert!(fans.stop());
        assert!(!taken.load(Ordering::Relaxed));
        assert!(matches!(fans.report(), Response::Error(_)), "the thread has ended");
    }

    #[test]
    fn gives_the_fan_back_before_sleep() {
        let taken = Arc::new(AtomicBool::new(false));
        let fans = start_with(&taken);
        fans.control(vec![FanRule { id: "fan".into(), mode: FanMode::Fixed(50) }]);
        fans.sleep();
        assert!(!taken.load(Ordering::Relaxed));
    }

    #[test]
    fn refuses_what_makes_no_sense() {
        let fans = start_with(&Arc::default());
        let rules = vec![FanRule { id: "fan".into(), mode: FanMode::Fixed(101) }];
        assert!(matches!(fans.control(rules), Response::Error(_)));
        let Response::Fans { report: FanReport { fans, .. }, .. } = fans.report() else {
            panic!("no report")
        };
        assert_eq!(fans[0].rpm, Some(900));
    }

    #[test]
    fn notices_that_the_thread_is_stuck_only_with_a_fan() {
        let now = Instant::now();
        let mut pulse = Pulse { at: now, busy: true, asked: None };
        assert!(!is_stuck(&pulse, now + STUCK));
        assert!(is_stuck(&pulse, now + STUCK * 2));
        pulse.busy = false;
        assert!(!is_stuck(&pulse, now + STUCK * 2));
    }
}
