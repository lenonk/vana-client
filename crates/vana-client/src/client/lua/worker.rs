//! The mods' frame ([`super::frame`]) on a thread of its own. The main thread lends it the world and the game UI at
//! the end of a frame's drawing, and takes them back when it next needs them. The GPU submit, the present and the
//! wait for the next frame run meanwhile; nothing on the main thread touches either while they are lent.

use super::super::World;
use super::super::game_ui::GameUi;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

struct Job {
    w: *mut World,
    gu: *const GameUi,
}

// Safety: the main thread leaves both alone until `join` has the job back (see `Worker::lend`).
unsafe impl Send for Job {}

type Done = std::thread::Result<Duration>;

/// The thread, started at the first lend, and whether a frame is out on it.
#[derive(Default)]
pub(in crate::client) struct Worker {
    chan: Option<(Sender<Job>, Receiver<Done>)>,
    lent: bool,
    no_thread: bool,
}

impl Worker {
    /// Starts the mods' frame on the thread; false when it could not (the caller runs it here).
    ///
    /// Safety: until [`Worker::join`], the caller touches neither `w` nor `gu`, nor anything sharing an `Rc` or a
    /// `RefCell` with them.
    pub unsafe fn lend(&mut self, w: &mut World, gu: Option<&GameUi>) -> bool {
        debug_assert!(!self.lent);
        if self.chan.is_none() && !self.no_thread {
            self.chan = spawn();
            self.no_thread = self.chan.is_none();
        }
        let Some((tx, _)) = &self.chan else { return false };
        self.lent = tx.send(Job { w, gu: gu.map_or(std::ptr::null(), |g| g) }).is_ok();
        self.lent
    }

    pub fn lent(&self) -> bool {
        self.lent
    }

    /// Waits for a lent frame: how long the thread ran it and how long this waited. A panic there goes on here.
    pub fn join(&mut self) -> Option<(Duration, Duration)> {
        if !std::mem::take(&mut self.lent) {
            return None;
        }
        let t = Instant::now();
        match self.chan.as_ref().map(|(_, rx)| rx.recv()) {
            Some(Ok(Ok(ran))) => Some((ran, t.elapsed())),
            Some(Ok(Err(panic))) => std::panic::resume_unwind(panic),
            _ => panic!("the mods' thread ended with a frame lent"),
        }
    }
}

impl Drop for Worker {
    /// Not dropped before what it holds lent is back (App declares it before the world).
    fn drop(&mut self) {
        if self.lent
            && let Some((_, rx)) = &self.chan
        {
            let _ = rx.recv();
        }
    }
}

fn spawn() -> Option<(Sender<Job>, Receiver<Done>)> {
    let (tx, jobs) = channel::<Job>();
    let (done, rx) = channel();
    let started = std::thread::Builder::new().name("mods".into()).stack_size(16 << 20).spawn(move || {
        for job in jobs {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let t = Instant::now();
                // Safety: lent by `Worker::lend` until `join` has this answer.
                let (w, gu) = unsafe { (&mut *job.w, job.gu.as_ref()) };
                super::frame(w, gu);
                t.elapsed()
            }));
            if done.send(r).is_err() {
                break;
            }
        }
    });
    match started {
        Ok(_) => Some((tx, rx)),
        Err(e) => {
            log::warn!("mods: no thread of their own ({e}); their frame runs on the main thread");
            None
        }
    }
}
