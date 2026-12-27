//! The mods' frame ([`super::frame`]) on a thread of its own. The main thread lends it the world and the game UI at
//! the end of a frame's drawing, and takes them back when it next needs them. The GPU submit, the present and the
//! wait for the next frame run meanwhile; nothing on the main thread touches either while they are lent.
//!
//! The main thread never waits for a slow mod: taking the world back pauses the running handler at its next hook
//! (vm.rs), and the mod's other calls wait behind it for the next frame. What runs on the main thread (a filter, a
//! window's handler) has a small budget per frame and pauses the same way, finished in the mods' frame.

use super::super::World;
use super::super::game_ui::GameUi;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

struct Job {
    w: *mut World,
    gu: *const GameUi,
}

// Safety: the main thread leaves both alone until `join` has the job back (see `Worker::lend`).
unsafe impl Send for Job {}

type Done = std::thread::Result<Duration>;

static PAUSE: AtomicBool = AtomicBool::new(false);

/// The main thread's Lua per frame: past it, calls there pause and wait for the mods' frame.
const MAIN_BUDGET: Duration = Duration::from_millis(1);

thread_local! {
    /// This is the mods' thread.
    static MODS_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// This is the app's main thread (its Lua is budgeted), and what it has spent this frame.
    static MAIN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static MAIN_SPENT: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) };
    /// When the running pausable call on the main thread yields.
    static YIELD_AT: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

thread_local! {
    /// The mods' frame: the stage running, the mod in it, and whether the main thread's wait was noted.
    static STAGE: std::cell::Cell<&'static str> = const { std::cell::Cell::new("start") };
    static STAGE_MOD: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    static ASKED: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    static HOOK_TOLD: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// When the main thread asked for the world back (set by `join`).
static ASKED_AT: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
/// A stage holding the main thread this long is logged.
const SLOW_STAGE: Duration = Duration::from_millis(1);

fn asked_at() -> Option<Instant> {
    ASKED_AT.lock().ok().and_then(|t| *t)
}

/// The mods' frame moves on to `next` (`id`: the mod it runs for). The first mark after the main thread asks for the
/// world back notes the stage that held it (perf log).
pub(super) fn stage(next: &'static str, id: &str) {
    if !MODS_THREAD.get() {
        return;
    }
    if ASKED.get().is_none() && PAUSE.load(Ordering::Relaxed) {
        let now = Instant::now();
        ASKED.set(Some(now));
        let at = STAGE.get();
        let held = asked_at().map_or(Duration::ZERO, |t| now.saturating_duration_since(t));
        STAGE_MOD.with_borrow(|m| {
            super::super::perf::note(|| format!("mods asked back in {at} {m}"));
            if held >= SLOW_STAGE {
                log::info!("mods: {at} {m} held the main thread {:.2} ms", held.as_secs_f32() * 1000.0);
            }
        });
    }
    STAGE.set(next);
    HOOK_TOLD.set(0);
    STAGE_MOD.with_borrow_mut(|m| {
        m.clear();
        m.push_str(id);
    });
}

/// The hook ran while the main thread waits: logs once a stage where it stands and why it cannot pause, if so.
pub(super) fn hook_after_ask(why: Option<&str>, place: impl FnOnce() -> String) {
    if !MODS_THREAD.get() {
        return;
    }
    // 1: the first hook seen, 2: a reason told.
    let told = HOOK_TOLD.get();
    let first = told & 1 == 0;
    let reason = why.is_some() && told & 2 == 0;
    HOOK_TOLD.set(told | 1 | if why.is_some() { 2 } else { 0 });
    let since = asked_at().map_or(0.0, |t| t.elapsed().as_secs_f32() * 1000.0);
    if reason || (first && since >= 0.5) {
        let at = STAGE.get();
        let what = why.unwrap_or("pausing");
        STAGE_MOD.with_borrow(|m| {
            log::info!("mods: {at} {m}: first hook {since:.2} ms after the ask, {} ({what})", place())
        });
    }
}

/// The end of the mods' frame on the thread: how long it went on after the first mark that saw the ask.
fn stage_end() {
    stage("end", "");
    if let Some(t) = ASKED.take() {
        let after = t.elapsed();
        super::super::perf::note(|| format!("mods frame ended {:.2} ms after", after.as_secs_f32() * 1000.0));
        if after >= SLOW_STAGE {
            log::info!("mods: the frame went on {:.2} ms after the main thread asked", after.as_secs_f32() * 1000.0);
        }
    }
    STAGE.set("start");
}

fn on_main() -> bool {
    MAIN.get() && !MODS_THREAD.get()
}

/// A new frame on the main thread: its Lua budget starts over.
pub(in crate::client) fn main_frame() {
    MAIN.set(true);
    MAIN_SPENT.set(Duration::ZERO);
}

/// Runs `f` on the main thread without its budget: a frame that draws nothing has none to keep.
pub(in crate::client) fn unbudgeted<R>(f: impl FnOnce() -> R) -> R {
    let was = MAIN.replace(false);
    let r = f();
    MAIN.set(was);
    r
}

/// Calls wait for the mods' frame rather than start here: the main thread wants the world back, or its budget is spent.
pub(super) fn deferring() -> bool {
    if MODS_THREAD.get() { PAUSE.load(Ordering::Relaxed) } else { on_main() && MAIN_SPENT.get() >= MAIN_BUDGET }
}

/// The hook's question: the outermost pausable call yields now.
pub(super) fn yield_now() -> bool {
    if MODS_THREAD.get() { PAUSE.load(Ordering::Relaxed) } else { YIELD_AT.get().is_some_and(|t| Instant::now() >= t) }
}

/// An outermost call starts: on the main thread, it yields when the frame's budget runs out.
pub(super) fn arm() {
    YIELD_AT.set(on_main().then(|| Instant::now() + MAIN_BUDGET.saturating_sub(MAIN_SPENT.get())));
}

/// An outermost call ran `dt`: counted against the main thread's budget.
pub(super) fn spent(dt: Duration) {
    if on_main() {
        MAIN_SPENT.set(MAIN_SPENT.get() + dt);
    }
    YIELD_AT.set(None);
}

/// Tests: this thread as the mods' thread, the main thread waiting or not.
#[cfg(test)]
pub(super) fn pause_here(on: bool) {
    MODS_THREAD.set(true);
    PAUSE.store(on, Ordering::Relaxed);
}

/// Tests: this thread as the main thread, its budget spent or fresh.
#[cfg(test)]
pub(super) fn main_here(spent: bool) {
    MODS_THREAD.set(false);
    MAIN.set(true);
    MAIN_SPENT.set(if spent { MAIN_BUDGET } else { Duration::ZERO });
}

/// Tests: an ordinary thread again.
#[cfg(test)]
pub(super) fn plain_here() {
    MODS_THREAD.set(false);
    MAIN.set(false);
}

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
        if let Ok(mut a) = ASKED_AT.lock() {
            *a = Some(t);
        }
        PAUSE.store(true, Ordering::Relaxed);
        let done = self.chan.as_ref().map(|(_, rx)| rx.recv());
        PAUSE.store(false, Ordering::Relaxed);
        match done {
            Some(Ok(Ok(ran))) => {
                let waited = t.elapsed();
                if waited >= SLOW_STAGE {
                    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
                    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
                    let end = ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9;
                    log::info!(
                        "mods: the main thread waited {:.2} ms for the mods' frame (TMP mono {:.6})",
                        waited.as_secs_f32() * 1000.0,
                        end - waited.as_secs_f64()
                    );
                }
                Some((ran, waited))
            }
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
        MODS_THREAD.set(true);
        for job in jobs {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let t = Instant::now();
                // Safety: lent by `Worker::lend` until `join` has this answer.
                let (w, gu) = unsafe { (&mut *job.w, job.gu.as_ref()) };
                super::frame(w, gu);
                stage_end();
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
