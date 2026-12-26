//! The chat column's side of the app: when it exists, the thread that translates, and what the
//! column shows. Parsing and translating are in `eql-chat`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::Duration;

use eql_chat::chat::{Chat, ChatSnap};
use eql_chat::engine::{enabled, read_config, Config, Local};
use eql_chat::model::{bundled, download, progress_text, DownloadError, QWEN};
use eql_chat::parse::Channel;
use eql_chat::worker::step;
use eql_core::hub::LogPlugin;
use rune::Waker;

use crate::reader::lock;
use crate::settings::{models_dir, Settings};

/// How often the queue is looked at while there is nothing to translate.
const IDLE: Duration = Duration::from_millis(200);
/// Idle looks between two looks at the config file: about every 3 seconds.
const CONFIG_EVERY: u32 = 15;
const AFTER_BAD_CONFIG: Duration = Duration::from_secs(3);
const AFTER_FAILURE: Duration = Duration::from_secs(10);
/// A llama-server that fails to start this many times in a row is left alone.
const STARTS: u32 = 3;

/// Why nothing gets translated, and what to do about it.
enum Failure {
    /// Try again after this long.
    Wait(String, Duration),
    /// llama-server did not start: worth a few more tries.
    Start(String),
    /// Trying again would only repeat it.
    Final(String),
}

/// What the engine status starts with once lines get translated.
pub const READY: &str = "翻譯就緒";

struct Shared {
    /// Locked for moments only, never while the model runs or the log is read.
    chat: Mutex<Chat>,
    engine: Mutex<Option<Arc<Local>>>,
    exiting: AtomicBool,
    /// Goes up when the translation thread has news.
    news: AtomicU64,
    waker: Mutex<Option<Waker>>,
}

impl Shared {
    fn is_exiting(&self) -> bool {
        self.exiting.load(Ordering::SeqCst)
    }

    fn tell(&self) {
        self.news.fetch_add(1, Ordering::Release);
        let waker = lock(&self.waker).clone();
        if let Some(waker) = waker {
            waker();
        }
    }

    fn set_status(&self, status: &str) {
        lock(&self.chat).set_engine_status(status);
        self.tell();
    }

    /// Kills a llama-server this app started. None is started after it.
    fn stop(&self) {
        let mut slot = lock(&self.engine);
        self.exiting.store(true, Ordering::SeqCst);
        if let Some(engine) = slot.take() {
            engine.stop();
        }
    }
}

/// Hands the log's lines to the chat. Takes the lock per batch, so the window does not wait for the
/// rest of a big read.
pub struct ChatLog(Arc<Shared>);

impl LogPlugin for ChatLog {
    fn open(&mut self, path: &Path, window: &[String]) {
        lock(&self.0.chat).open(path, window);
    }

    fn lines(&mut self, lines: &[String]) {
        lock(&self.0.chat).lines(lines);
    }
}

/// What the column shows. Dropping it stops the translation.
pub struct ChatPane {
    shared: Arc<Shared>,
    pub snap: ChatSnap,
    /// Where the next typed line is meant to go.
    pub channel: Channel,
    /// How the last press of 複製 went. `None` before it.
    pub copied: Option<bool>,
    seen: u64,
    stale: bool,
}

impl ChatPane {
    /// `None` unless the installer put a llama-server next to the exe or `chat-engine.txt` exists.
    pub fn start(settings: &Settings) -> Option<Self> {
        let config_dir = settings.dir()?.to_path_buf();
        let bundled = bundled_config();
        if !enabled(&config_dir, bundled.as_ref()) {
            return None;
        }
        let shared = Arc::new(Shared {
            chat: Mutex::new(Chat::new()),
            engine: Mutex::new(None),
            exiting: AtomicBool::new(false),
            news: AtomicU64::new(0),
            waker: Mutex::new(None),
        });
        let translator = Translator { shared: shared.clone(), config_dir, bundled };
        std::thread::Builder::new()
            .name("chat-translator".into())
            .spawn(move || translator.run())
            .expect("start the translation thread");
        let snap = lock(&shared.chat).snapshot();
        Some(Self { shared, snap, channel: Channel::Guild, copied: None, seen: 0, stale: true })
    }

    pub fn log(&self) -> ChatLog {
        ChatLog(self.shared.clone())
    }

    pub fn set_waker(&self, waker: Waker) {
        *lock(&self.shared.waker) = Some(waker);
    }

    pub fn stop(&self) {
        self.shared.stop();
    }

    /// The log was read, so there may be new lines.
    pub fn mark_stale(&mut self) {
        self.stale = true;
    }

    /// Takes over what changed. While the chat is busy the old rows stay and the next frame tries again.
    pub fn refresh(&mut self) -> bool {
        let news = self.shared.news.load(Ordering::Acquire);
        if !self.stale && news == self.seen {
            return false;
        }
        let snap = match self.shared.chat.try_lock() {
            Ok(chat) => chat.snapshot(),
            Err(TryLockError::Poisoned(chat)) => chat.into_inner().snapshot(),
            Err(TryLockError::WouldBlock) => {
                self.stale = true;
                return false;
            }
        };
        self.stale = false;
        self.seen = news;
        let changed = snap != self.snap;
        self.snap = snap;
        changed
    }

    pub fn retry(&mut self, id: u64) {
        self.change(|chat| chat.request(id));
    }

    pub fn compose(&mut self, words: &str) {
        let channel = self.channel;
        self.change(|chat| chat.compose(channel, words));
        self.copied = None;
    }

    /// Changes the chat and shows the result right away.
    fn change<T>(&mut self, act: impl FnOnce(&mut Chat) -> T) {
        let mut chat = lock(&self.shared.chat);
        act(&mut chat);
        self.snap = chat.snapshot();
    }

    /// What to paste into the game, once it is translated.
    pub fn paste(&self) -> Option<String> {
        self.snap.outgoing.as_ref()?.paste.clone()
    }
}

impl Drop for ChatPane {
    fn drop(&mut self) {
        self.stop();
    }
}

fn bundled_config() -> Option<Config> {
    let exe = std::env::current_exe().ok()?;
    bundled(exe.parent()?, &models_dir()?)
}

struct Translator {
    shared: Arc<Shared>,
    config_dir: PathBuf,
    bundled: Option<Config>,
}

impl Translator {
    /// Translates until the app ends. After a failure it reads the config again, so editing the
    /// file needs no restart.
    fn run(self) {
        // Failed starts in a row, all with `last`.
        let mut starts = 0;
        let mut last = None;
        while !self.shared.is_exiting() {
            let config = self.config();
            if last.as_ref() != Some(&config) {
                starts = 0;
                last = Some(config.clone());
            }
            let (status, wait) = match self.translate(&config) {
                Ok(()) => {
                    // The server was up.
                    starts = 0;
                    continue;
                }
                Err(Failure::Wait(status, wait)) => (status, Some(wait)),
                Err(Failure::Start(status)) => {
                    starts += 1;
                    (status, (starts < STARTS).then_some(AFTER_FAILURE))
                }
                Err(Failure::Final(status)) => (status, None),
            };
            if let Some(wait) = wait {
                self.shared.set_status(&status);
                std::thread::sleep(wait);
                continue;
            }
            self.shared.set_status(&format!("{status}。已停止重試，改了 chat-engine.txt 或重開 EQL DPS 才會再試"));
            while !self.shared.is_exiting() && self.config() == config {
                std::thread::sleep(AFTER_BAD_CONFIG);
            }
        }
    }

    /// Loads the model and works through the queue until the config changes or the server ends.
    fn translate(&self, config: &Result<Config, String>) -> Result<(), Failure> {
        let off = |err: String| format!("翻譯沒開：{err}");
        let config = config.as_ref().map_err(|err| Failure::Wait(err.clone(), AFTER_BAD_CONFIG))?;
        self.fetch_bundled_model(config).map_err(|err| match err.corrupt {
            true => Failure::Final(off(err.text)),
            false => Failure::Wait(off(err.text), AFTER_FAILURE),
        })?;
        let label = config.label();
        let engine = Arc::new(Local::new(config.clone()));
        {
            let mut slot = lock(&self.shared.engine);
            // Checked under the lock `stop` takes, so an engine made after `stop` is never started.
            if self.shared.is_exiting() {
                return Ok(());
            }
            *slot = Some(engine.clone());
        }
        self.shared.set_status(&format!("載入模型中：{label}"));
        engine.ensure_ready().map_err(|err| Failure::Start(off(err)))?;
        self.shared.set_status(&format!("{READY}：{label}"));
        let mut idle = 0;
        while !self.shared.is_exiting() {
            if step(&self.shared.chat, engine.as_ref()) {
                self.shared.tell();
                if engine.is_down() {
                    // Start over, so that the failed starts are counted.
                    break;
                }
                continue;
            }
            std::thread::sleep(IDLE);
            idle += 1;
            if idle % CONFIG_EVERY == 0 && self.config().as_ref() != Ok(config) {
                break;
            }
        }
        // Dropping the last handle stops a server this app started, before the next config starts its own.
        *lock(&self.shared.engine) = None;
        Ok(())
    }

    fn config(&self) -> Result<Config, String> {
        read_config(&self.config_dir, self.bundled.as_ref())
    }

    /// Downloads the bundled model if this config uses it and it is not there yet.
    fn fetch_bundled_model(&self, config: &Config) -> Result<(), DownloadError> {
        let (Config::Spawn { gguf, .. }, Some(Config::Spawn { gguf: ours, .. })) = (config, &self.bundled) else {
            return Ok(());
        };
        if gguf != ours {
            return Ok(());
        }
        let dir = ours.parent().ok_or_else(|| "模型路徑不對".to_string())?;
        let mut progress = |done, total| self.shared.set_status(&progress_text(done, total));
        download(&QWEN, dir, &mut progress, &self.shared.exiting).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("eql-dps-chat-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn no_chat_without_a_server_or_a_config() {
        let dir = temp("off");
        assert!(ChatPane::start(&Settings::new(dir.clone())).is_none());
        assert!(ChatPane::start(&Settings::new(PathBuf::new())).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_bad_config_is_told_in_the_column() {
        let dir = temp("bad");
        fs::write(dir.join("chat-engine.txt"), "url=http://example.com\n").unwrap();
        let mut pane = ChatPane::start(&Settings::new(dir.clone())).unwrap();
        for _ in 0..200 {
            pane.refresh();
            if !pane.snap.engine.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(pane.snap.engine.contains("這台電腦"), "{}", pane.snap.engine);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn stop_ends_the_server_this_app_started() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp("stop");
        let server = dir.join("server.sh");
        let pid_file = dir.join("pid");
        let script = format!("#!/bin/sh\necho $$ > {0}.new && mv {0}.new {0}\nexec sleep 60\n", pid_file.display());
        fs::write(&server, script).unwrap();
        fs::set_permissions(&server, fs::Permissions::from_mode(0o755)).unwrap();
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let config = format!("server={}\ngguf=none.gguf\nport={port}\n", server.display());
        fs::write(dir.join("chat-engine.txt"), config).unwrap();

        let pane = ChatPane::start(&Settings::new(dir.clone())).unwrap();
        let pid = (0..500)
            .find_map(|_| {
                std::thread::sleep(Duration::from_millis(20));
                fs::read_to_string(&pid_file).ok()
            })
            .expect("the server starts");
        let process = PathBuf::from(format!("/proc/{}", pid.trim()));
        assert!(process.exists());
        pane.stop();
        assert!(!process.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
