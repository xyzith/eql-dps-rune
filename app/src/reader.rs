//! Reads the log on its own thread, so a slow disk or a big file never holds up a frame.
//!
//! The window sends jobs and is woken after each one. Numbers come from [`Reader::try_meter`], which
//! does not wait: while the thread is busy with the meter the window keeps showing what it has.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};

use eql_core::hub::Follow;
use eql_core::logs::{list_logs, newer_log, newest_log, LogFile};
use eql_core::meter::Meter;
use rune::Waker;

use crate::chat::ChatLog;
use crate::settings::Settings;

/// How often a log that stands still is checked against the others in its folder.
const FOLLOW_EVERY_MS: u64 = 2000;
/// How often the folder is listed again: a new character's log shows up once the game writes it.
const LIST_EVERY_MS: u64 = 5000;

/// Every job carries the window's clock in milliseconds.
enum Job {
    /// Read what was appended.
    Tick(u64),
    /// Follow whichever log the game writes.
    Auto(u64),
    /// Stay on this log.
    Pin(PathBuf, u64),
    /// Whether to empty a log that grew too big.
    ClearLog(bool, u64),
}

/// What the log dropdown shows.
#[derive(Clone, Debug, Default)]
pub struct Logs {
    pub files: Vec<LogFile>,
    pub auto: bool,
}

struct Shared {
    meter: Mutex<Meter>,
    logs: Mutex<Logs>,
    /// Jobs finished, counting the opening one.
    done: AtomicU64,
    waker: Mutex<Option<Waker>>,
}

pub struct Reader {
    jobs: Sender<Job>,
    sent: u64,
    shared: Arc<Shared>,
}

impl Reader {
    /// Starts the thread, which first opens the log to follow. It ends when the `Reader` is dropped.
    /// `chat` gets the same lines, when there is a chat column.
    pub fn start(settings: Settings, log_dir: PathBuf, chat: Option<ChatLog>) -> Self {
        let shared = Arc::new(Shared {
            meter: Mutex::new(Meter::empty()),
            logs: Mutex::new(Logs { files: Vec::new(), auto: true }),
            done: AtomicU64::new(0),
            waker: Mutex::new(None),
        });
        let (jobs, inbox) = channel();
        let worker =
            Worker { shared: shared.clone(), settings, log_dir, chat, auto: true, absent: false, next_follow: 0, next_list: 0 };
        std::thread::Builder::new()
            .name("log-reader".into())
            .spawn(move || worker.run(inbox))
            .expect("start the log reader thread");
        // The opening counts as a job already sent.
        Self { jobs, sent: 1, shared }
    }

    pub fn set_waker(&self, waker: Waker) {
        *lock(&self.shared.waker) = Some(waker);
    }

    /// Goes up each time the thread finishes a job.
    pub fn done(&self) -> u64 {
        self.shared.done.load(Ordering::Acquire)
    }

    /// Skipped while the thread is still busy, so jobs do not pile up behind a slow read.
    pub fn tick(&mut self, now_ms: u64) {
        if self.done() == self.sent {
            self.send(Job::Tick(now_ms));
        }
    }

    pub fn auto(&mut self, now_ms: u64) {
        self.send(Job::Auto(now_ms));
    }

    pub fn pin(&mut self, path: PathBuf, now_ms: u64) {
        self.send(Job::Pin(path, now_ms));
    }

    pub fn clear_log(&mut self, on: bool, now_ms: u64) {
        self.send(Job::ClearLog(on, now_ms));
    }

    fn send(&mut self, job: Job) {
        if self.jobs.send(job).is_ok() {
            self.sent += 1;
        }
    }

    /// `None` while the thread is reading.
    pub fn try_meter(&self) -> Option<MutexGuard<'_, Meter>> {
        match self.shared.meter.try_lock() {
            Ok(meter) => Some(meter),
            Err(TryLockError::Poisoned(meter)) => Some(meter.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    pub fn logs(&self) -> Logs {
        lock(&self.shared.logs).clone()
    }
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct Worker {
    shared: Arc<Shared>,
    settings: Settings,
    log_dir: PathBuf,
    chat: Option<ChatLog>,
    auto: bool,
    /// The current path had no file when it was opened, so nothing reads it.
    absent: bool,
    next_follow: u64,
    next_list: u64,
}

impl Worker {
    fn run(mut self, inbox: Receiver<Job>) {
        // Before the first read: reading a new line is what empties a log.
        lock(&self.shared.meter).set_auto_clear(self.settings.clear_log());
        self.open_remembered();
        self.finish(0);
        for job in inbox {
            let now = match job {
                Job::Tick(now) => {
                    self.poll(now);
                    self.follow_newer(now);
                    now
                }
                Job::Auto(now) => {
                    self.auto = true;
                    self.next_follow = 0;
                    self.next_list = 0;
                    // The lines not read yet still belong to the current log.
                    self.poll(now);
                    if let Some(path) = self.better_log() {
                        self.open(path);
                    }
                    self.poll(now);
                    now
                }
                Job::ClearLog(on, now) => {
                    lock(&self.shared.meter).set_auto_clear(on);
                    now
                }
                Job::Pin(path, now) => {
                    self.auto = false;
                    self.next_list = 0;
                    self.poll(now);
                    // Opening the log again would cut the fight going on in two.
                    if self.log_path().as_ref() != Some(&path) || self.absent {
                        self.open(path);
                        self.poll(now);
                    }
                    now
                }
            };
            self.finish(now);
        }
    }

    /// The log from last time, or a better one.
    fn open_remembered(&mut self) {
        let last = self.settings.log_path();
        let path = last.as_deref().and_then(newer_log).or_else(|| last.clone().filter(|path| path.exists()));
        if let Some(path) = path.or_else(|| newest_log(&self.log_dir)).or(last) {
            self.open(path);
        }
        self.poll(0);
    }

    /// The log to change to, if any: a newer one next to the current one. When the current one is
    /// missing, also itself once the game has written it, or the newest in the default folder.
    fn better_log(&self) -> Option<PathBuf> {
        let current = self.log_path();
        let newer = current.as_deref().and_then(newer_log);
        if newer.is_some() || self.follow() != Follow::Missing {
            return newer;
        }
        match current {
            // An open log that fails to read once is not opened again: that would cut the fight in two.
            Some(path) if path.exists() => self.absent.then_some(path),
            _ => newest_log(&self.log_dir),
        }
    }

    fn open(&mut self, path: PathBuf) {
        self.settings.save_log_path(&path);
        self.absent = !path.exists();
        // A log that cannot be opened shows as missing in the follow status.
        let _ = match &mut self.chat {
            Some(chat) => lock(&self.shared.meter).open_path_with(path, &mut [chat]),
            None => lock(&self.shared.meter).open_path(path),
        };
    }

    fn poll(&mut self, now: u64) {
        match &mut self.chat {
            Some(chat) => lock(&self.shared.meter).poll_with(now, &mut [chat]),
            None => lock(&self.shared.meter).poll(now),
        }
    }

    fn follow(&self) -> Follow {
        lock(&self.shared.meter).follow()
    }

    fn log_path(&self) -> Option<PathBuf> {
        let path = lock(&self.shared.meter).log_path().to_string();
        (!path.is_empty()).then(|| PathBuf::from(path))
    }

    /// Changes character when the current log stands still and another one is being written.
    fn follow_newer(&mut self, now: u64) {
        if !self.auto || now < self.next_follow {
            return;
        }
        self.next_follow = now + FOLLOW_EVERY_MS;
        if self.follow() == Follow::Following {
            return;
        }
        if let Some(path) = self.better_log() {
            self.open(path);
            self.poll(now);
            self.next_list = 0;
        }
    }

    fn finish(&mut self, now: u64) {
        if now >= self.next_list {
            self.next_list = now + LIST_EVERY_MS;
            let current = self.log_path();
            let dir = current.as_deref().and_then(Path::parent).unwrap_or(&self.log_dir);
            let files = list_logs(dir);
            *lock(&self.shared.logs) = Logs { files, auto: self.auto };
        }
        self.shared.done.fetch_add(1, Ordering::Release);
        let waker = lock(&self.shared.waker).clone();
        if let Some(waker) = waker {
            waker();
        }
    }
}
