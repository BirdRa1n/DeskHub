//! Answers requests. One thread owns the hardware and does one thing at a time.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use anyhow::Result;
use hub_ipc::Stream;
use hub_ipc::helper::{Request, Response};
use hub_openrgb::Hardware;

/// Then the service ends. The lights stay as they are without it.
const IDLE: Duration = Duration::from_secs(300);
/// More at once are not expected, and are turned away.
const CLIENTS: usize = 8;

pub enum Job {
    Answer(Request, Sender<Response>),
    Stop,
}

pub fn accept(jobs: Sender<Job>) -> Result<()> {
    let listener = hub_ipc::helper::listen()?;
    let jobs = Arc::new(Mutex::new(jobs));
    let clients = Arc::new(AtomicUsize::new(0));
    thread::spawn(move || {
        for stream in hub_ipc::incoming(&listener) {
            if clients.load(Ordering::Relaxed) >= CLIENTS {
                continue;
            }
            clients.fetch_add(1, Ordering::Relaxed);
            let (jobs, clients) = (jobs.clone(), clients.clone());
            thread::spawn(move || {
                if let Err(error) = answer(stream, &jobs) {
                    eprintln!("client error: {error:#}");
                }
                clients.fetch_sub(1, Ordering::Relaxed);
            });
        }
    });
    Ok(())
}

fn answer(mut stream: Stream, jobs: &Mutex<Sender<Job>>) -> Result<()> {
    let response = match hub_ipc::receive(&mut stream) {
        Err(error) => Response::Error(error.to_string()),
        Ok(request) => {
            let (reply, answer) = mpsc::channel();
            jobs.lock().unwrap().send(Job::Answer(request, reply))?;
            answer.recv()?
        }
    };
    hub_ipc::send(&mut stream, &response)
}

/// Until nobody asks for a while, or until it has to stop.
pub fn work(jobs: &Receiver<Job>) {
    let mut hardware = None;
    loop {
        match jobs.recv_timeout(IDLE) {
            Ok(Job::Answer(request, reply)) => {
                // The client may be gone.
                let _ = reply.send(respond(&mut hardware, &request));
            }
            Ok(Job::Stop) | Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                return;
            }
        }
    }
}

fn respond(hardware: &mut Option<Hardware>, request: &Request) -> Response {
    let hardware = match hardware {
        Some(hardware) => hardware,
        none => match Hardware::detect() {
            Ok(found) => none.insert(found),
            Err(error) => return Response::Error(format!("{error:#}")),
        },
    };
    match request {
        Request::Parts => {
            Response::Parts { parts: hardware.parts(), pawnio: hub_openrgb::has_pawnio() }
        }
        Request::Apply { id, lighting } => match hardware.apply(id, lighting) {
            Ok(()) => Response::Ok,
            Err(error) => Response::Error(format!("{error:#}")),
        },
    }
}
