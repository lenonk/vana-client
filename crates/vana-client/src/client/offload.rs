//! A thread for the main thread's work that can run beside it (the UI's tessellation while the world draws): jobs in
//! order, each answer waited for where it is needed.

use std::sync::mpsc::{Receiver, Sender, channel};

type Job = Box<dyn FnOnce() + Send>;

/// The thread, started with the first job; jobs run here when it cannot start.
#[derive(Default)]
pub struct Helper {
    tx: Option<Sender<Job>>,
    no_thread: bool,
}

/// A job's answer to come.
pub enum Pending<T> {
    Out(Receiver<std::thread::Result<T>>),
    Done(T),
}

impl Helper {
    pub fn run<T: Send + 'static>(&mut self, f: impl FnOnce() -> T + Send + 'static) -> Pending<T> {
        if self.tx.is_none() && !self.no_thread {
            self.tx = spawn();
            self.no_thread = self.tx.is_none();
        }
        let Some(tx) = &self.tx else { return Pending::Done(f()) };
        let (done, rx) = channel();
        let job: Job = Box::new(move || {
            let _ = done.send(std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)));
        });
        match tx.send(job) {
            Ok(()) => Pending::Out(rx),
            Err(e) => {
                // The thread is gone: the job runs here.
                (e.0)();
                Pending::Out(rx)
            }
        }
    }
}

impl<T> Pending<T> {
    /// The answer, waited for. A panic in the job goes on here.
    pub fn wait(self) -> T {
        match self {
            Pending::Done(t) => t,
            Pending::Out(rx) => match rx.recv() {
                Ok(Ok(t)) => t,
                Ok(Err(panic)) => std::panic::resume_unwind(panic),
                Err(_) => panic!("the helper thread dropped a job"),
            },
        }
    }
}

fn spawn() -> Option<Sender<Job>> {
    let (tx, rx) = channel::<Job>();
    let started = std::thread::Builder::new().name("helper".into()).spawn(move || {
        for job in rx {
            job();
        }
    });
    match started {
        Ok(_) => Some(tx),
        Err(e) => {
            log::warn!("no helper thread ({e}); its work runs on the main thread");
            None
        }
    }
}
