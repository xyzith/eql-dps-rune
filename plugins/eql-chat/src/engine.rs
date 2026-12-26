use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};

use crate::translate::Engine;

/// The chat plugin's only setting, in the app config directory. It is optional: without it the app
/// uses the llama-server the installer bundled (see `model::bundled`). When present it wins. Either
///
/// ```text
/// server=C:\llama\llama-server.exe      # EQL DPS starts this llama-server
/// gguf=C:\llama\Qwen2.5-7B-Instruct-Q4_K_M.gguf
/// port=8765                             # optional: without it the app picks a free one
/// gpu_layers=20                         # optional: without it llama-server fits them to the free VRAM
/// ```
///
/// or `url=http://127.0.0.1:11434` plus `model=...` for a server that is already running.
pub const CONFIG_FILE: &str = "chat-engine.txt";


#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Config {
    /// Start `server` with `gguf`, and stop it when the app exits. What is `None` is picked at each start.
    Spawn { server: PathBuf, gguf: PathBuf, port: Option<u16>, gpu_layers: Option<u32> },
    /// Talk to a server someone else runs.
    Remote { url: String, model: String },
}

/// Where a server without a port of its own goes, if nothing else is there.
const DEFAULT_PORT: u16 = 8765;

/// The whole host has to match: `http://localhost.example.com` and `http://localhost@example.com`
/// start like this machine but are not it.
fn on_this_machine(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split(['/', '\\', '?', '#']).next().unwrap_or("");
    let host = match authority.split_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() => host,
        Some(_) => return false,
        None => authority,
    };
    host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost")
}

/// `DEFAULT_PORT`, or any free one while another program has it.
fn free_port() -> u16 {
    let bind = |port| TcpListener::bind((Ipv4Addr::LOCALHOST, port)).and_then(|listener| listener.local_addr());
    let default = SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_PORT));
    // Windows also lets this bind while another program listens on every address, so ask first.
    let taken = TcpStream::connect_timeout(&default, Duration::from_millis(300)).is_ok();
    let port = if taken { bind(0) } else { bind(DEFAULT_PORT).or_else(|_| bind(0)) };
    port.map_or(DEFAULT_PORT, |addr| addr.port())
}

/// Windows ends a program with this when a DLL it needs is not there (STATUS_DLL_NOT_FOUND).
const DLL_NOT_FOUND: i32 = 0xC000_0135_u32 as i32;

fn why_it_ended(status: ExitStatus) -> String {
    if status.code() == Some(DLL_NOT_FOUND) {
        return "llama-server 缺少 DLL，請安裝 Microsoft Visual C++ Redistributable（x64）".into();
    }
    format!("llama-server 結束了（{status}），檢查 gguf 路徑和顯卡驅動")
}

impl Config {
    pub fn parse(text: &str) -> Result<Config, String> {
        let mut server = None;
        let mut gguf = None;
        let mut port = None;
        let mut gpu_layers = None;
        let mut url = None;
        let mut model = String::new();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(format!("看不懂這行：{line}"));
            };
            let value = value.trim().trim_matches('"');
            match key.trim() {
                "server" => server = Some(PathBuf::from(value)),
                "gguf" => gguf = Some(PathBuf::from(value)),
                "port" => port = Some(value.parse().map_err(|_| format!("port 不是數字：{value}"))?),
                "gpu_layers" => {
                    gpu_layers = Some(value.parse().map_err(|_| format!("gpu_layers 不是數字：{value}"))?);
                }
                "url" => url = Some(value.trim_end_matches('/').to_string()),
                "model" => model = value.to_string(),
                other => return Err(format!("不認得的設定：{other}")),
            }
        }
        if let Some(url) = url {
            if !on_this_machine(&url) {
                return Err("url 只能是這台電腦（127.0.0.1 或 localhost）".into());
            }
            return Ok(Config::Remote { url, model });
        }
        match (server, gguf) {
            (Some(server), Some(gguf)) => Ok(Config::Spawn { server, gguf, port, gpu_layers }),
            _ => Err("要嘛填 server 和 gguf，要嘛填 url".into()),
        }
    }

    /// What starts the server on `port`. `None` when someone else runs it.
    fn spawn_args(&self, port: u16) -> Option<Vec<String>> {
        let Config::Spawn { gguf, gpu_layers, .. } = self else {
            return None;
        };
        let mut args: Vec<String> = vec![
            "-m".into(),
            gguf.display().to_string(),
            "--host".into(),
            "127.0.0.1".into(),
            "--port".into(),
            port.to_string(),
            "-c".into(),
            "2048".into(),
            "--parallel".into(),
            "1".into(),
        ];
        if let Some(layers) = gpu_layers {
            args.extend(["-ngl".into(), layers.to_string()]);
        }
        Some(args)
    }

    /// One short label for the window.
    pub fn label(&self) -> String {
        match self {
            Config::Spawn { gguf, .. } => {
                // Unix Path keeps `\`, so a Windows path is split by hand.
                let path = gguf.display().to_string();
                let name = path.rsplit(['\\', '/']).next().unwrap_or("");
                let stem = name.strip_suffix(".gguf").unwrap_or(name);
                if stem.is_empty() { "llama-server".into() } else { stem.to_string() }
            }
            Config::Remote { model, url } if model.is_empty() => url.clone(),
            Config::Remote { model, .. } => model.clone(),
        }
    }
}

/// The manual config if `chat-engine.txt` exists, else the bundled one. Nothing is written.
pub fn read_config(dir: &Path, bundled: Option<&Config>) -> Result<Config, String> {
    let file = dir.join(CONFIG_FILE);
    match std::fs::read_to_string(&file) {
        Ok(text) => Config::parse(&text).map_err(|err| format!("{}：{err}", file.display())),
        Err(_) => bundled.cloned().ok_or_else(|| format!("沒有安裝聊天翻譯，也沒有 {}", file.display())),
    }
}

/// Chat is on when the installer bundled a server or someone wrote `chat-engine.txt`.
/// Off means no chat column, no log parsing for chat, and no server on the GPU.
pub fn enabled(dir: &Path, bundled: Option<&Config>) -> bool {
    bundled.is_some() || dir.join(CONFIG_FILE).is_file()
}

/// The model's reply text, without a Qwen3 `<think>` block.
pub fn reply_text(body: &Value) -> Option<String> {
    let content = body.get("choices")?.get(0)?.get("message")?.get("content")?.as_str()?;
    let content = match content.find("</think>") {
        Some(end) => &content[end + "</think>".len()..],
        None => content,
    };
    Some(content.trim().to_string())
}

pub fn request_body(model: &str, system: &str, shots: &[(&str, &str)], user: &str) -> Value {
    let mut messages = vec![json!({"role": "system", "content": system})];
    for (asked, answered) in shots {
        messages.push(json!({"role": "user", "content": asked}));
        messages.push(json!({"role": "assistant", "content": answered}));
    }
    messages.push(json!({"role": "user", "content": user}));
    json!({
        "model": model,
        "messages": messages,
        "temperature": 0.1,
        "max_tokens": 160,
        "stream": false,
        "chat_template_kwargs": {"enable_thinking": false},
    })
}

/// Puts a spawned server in a job that dies with this process, so a forced quit leaves no server behind.
#[cfg(windows)]
fn tie_to_this_process(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    // The handle is never closed on purpose: Windows closes it when this process ends, and that kills the job.
    static JOB: OnceLock<usize> = OnceLock::new();
    let job = *JOB.get_or_init(|| unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return 0;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const core::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        job as usize
    });
    if job != 0 {
        unsafe {
            AssignProcessToJobObject(job as _, child.as_raw_handle() as _);
        }
    }
}

/// A program that misses a DLL then ends with `DLL_NOT_FOUND`. Otherwise Windows shows a message box
/// and the program waits for an answer to it. Children inherit this from the process.
#[cfg(windows)]
fn no_error_boxes() {
    use windows_sys::Win32::System::Diagnostics::Debug::{GetErrorMode, SetErrorMode, SEM_FAILCRITICALERRORS};
    unsafe {
        SetErrorMode(GetErrorMode() | SEM_FAILCRITICALERRORS);
    }
}

#[cfg(not(windows))]
fn tie_to_this_process(_child: &Child) {}

/// A local OpenAI-compatible server. In spawn mode the child starts on the first request.
pub struct Local {
    config: Config,
    child: Mutex<Option<Child>>,
    /// Where a spawned server is. Picked at each start when the config names none.
    port: AtomicU16,
    /// The last `ensure_ready` failed.
    down: AtomicBool,
    /// Set by `stop`. After it no new server starts, so app exit cannot race a queued job.
    stopped: AtomicBool,
    /// How long a spawned server gets to load the model.
    pub load_wait: Duration,
}

impl Local {
    pub fn new(config: Config) -> Self {
        let port = match &config {
            Config::Spawn { port: Some(port), .. } => *port,
            _ => DEFAULT_PORT,
        };
        Self {
            config,
            child: Mutex::new(None),
            port: AtomicU16::new(port),
            down: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            load_wait: Duration::from_secs(180),
        }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    fn base_url(&self) -> String {
        match &self.config {
            Config::Spawn { .. } => format!("http://127.0.0.1:{}", self.port.load(Ordering::SeqCst)),
            Config::Remote { url, .. } => url.clone(),
        }
    }

    /// The server did not start, or it ended since. Each later request would start it once more.
    pub fn is_down(&self) -> bool {
        self.down.load(Ordering::SeqCst)
    }

    fn healthy(&self) -> bool {
        let url = format!("{}/health", self.base_url());
        matches!(ureq::get(&url).timeout(Duration::from_secs(2)).call(), Ok(resp) if resp.status() == 200)
    }

    /// Starts the server if this engine owns it and nothing answers yet, then waits for `/health`.
    /// A server already answering on the port the config names is used as is. Without one a free port
    /// is picked, so chat never goes to whatever program has the usual port.
    /// The child lock is not held while the model loads, so `stop` never waits on a load.
    pub fn ensure_ready(&self) -> Result<(), String> {
        let ready = self.start();
        self.down.store(ready.is_err(), Ordering::SeqCst);
        ready
    }

    fn start(&self) -> Result<(), String> {
        let Config::Spawn { server, port, .. } = &self.config else {
            return Ok(());
        };
        if self.stopped.load(Ordering::SeqCst) {
            return Err("翻譯已停止".into());
        }
        {
            let mut child = self.child.lock().map_err(|_| "llama-server 狀態壞了".to_string())?;
            if let Some(running) = child.as_mut() {
                if matches!(running.try_wait(), Ok(None)) && self.healthy() {
                    return Ok(());
                }
            }
            if child.is_none() {
                match port {
                    Some(_) if self.healthy() => return Ok(()),
                    Some(_) => {}
                    None => self.port.store(free_port(), Ordering::SeqCst),
                }
                let mut command = Command::new(server);
                command
                    .args(self.config.spawn_args(self.port.load(Ordering::SeqCst)).unwrap_or_default())
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                    command.creation_flags(CREATE_NO_WINDOW);
                    no_error_boxes();
                }
                let started = command.spawn().map_err(|err| format!("開不了 {}：{err}", server.display()))?;
                tie_to_this_process(&started);
                *child = Some(started);
            }
        }
        let step = Duration::from_millis(500);
        let mut waited = Duration::ZERO;
        while waited < self.load_wait {
            {
                let mut child = self.child.lock().map_err(|_| "llama-server 狀態壞了".to_string())?;
                let Some(running) = child.as_mut() else {
                    return Err("llama-server 已停止".into());
                };
                if let Ok(Some(status)) = running.try_wait() {
                    *child = None;
                    return Err(why_it_ended(status));
                }
            }
            if self.healthy() {
                return Ok(());
            }
            std::thread::sleep(step);
            waited += step;
        }
        self.kill();
        Err("模型載入超過時間".into())
    }

    /// Kills a server this engine started, and refuses to start another. A server it found running is left alone.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.kill();
    }

    fn kill(&self) {
        if let Ok(mut child) = self.child.lock() {
            if let Some(mut running) = child.take() {
                let _ = running.kill();
                let _ = running.wait();
            }
        }
    }
}

impl Engine for Local {
    fn complete(&self, system: &str, shots: &[(&str, &str)], user: &str) -> Result<String, String> {
        self.ensure_ready()?;
        let model = match &self.config {
            Config::Remote { model, .. } => model.as_str(),
            Config::Spawn { .. } => "local",
        };
        let url = format!("{}/v1/chat/completions", self.base_url());
        let response = ureq::post(&url).timeout(Duration::from_secs(60)).send_json(request_body(model, system, shots, user));
        let body: Value = match response {
            Ok(resp) => resp.into_json().map_err(|err| format!("回應看不懂：{err}"))?,
            Err(ureq::Error::Status(code, resp)) => {
                let detail = resp.into_string().unwrap_or_default();
                return Err(format!("伺服器回 {code}：{}", detail.chars().take(120).collect::<String>()));
            }
            Err(err) => return Err(format!("連不上 {}：{err}", self.base_url())),
        };
        reply_text(&body).ok_or_else(|| "回應裡沒有譯文".into())
    }
}

impl Drop for Local {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};

    #[test]
    fn spawn_config_and_its_arguments() {
        let config = Config::parse(
            "# comment\nserver=C:\\llama\\llama-server.exe\ngguf=\"C:\\llama\\Qwen2.5-1.5B-Instruct-Q4_K_M.gguf\"\nport=9000\n",
        )
        .unwrap();
        assert_eq!(Local::new(config.clone()).base_url(), "http://127.0.0.1:9000");
        assert_eq!(config.label(), "Qwen2.5-1.5B-Instruct-Q4_K_M");
        let args = config.spawn_args(9000).unwrap();
        assert!(args.windows(2).any(|pair| pair == ["--host", "127.0.0.1"]));
        assert!(!args.contains(&"-ngl".to_string()), "llama-server picks the layers itself");
        let set = Config::parse("server=s\ngguf=g\ngpu_layers=20\n").unwrap().spawn_args(1).unwrap();
        assert!(set.windows(2).any(|pair| pair == ["-ngl", "20"]));
        assert!(args.windows(2).any(|pair| pair == ["--port", "9000"]));
    }

    #[test]
    fn remote_config_stays_on_this_machine() {
        let config = Config::parse("url=http://127.0.0.1:11434/\nmodel=qwen2.5:1.5b").unwrap();
        assert_eq!(config, Config::Remote { url: "http://127.0.0.1:11434".into(), model: "qwen2.5:1.5b".into() });
        assert!(config.spawn_args(1).is_none());
        assert!(Config::parse("url=http://LOCALHOST:1/v1").is_ok());
        for elsewhere in [
            "https://api.example.com",
            "http://127.0.0.1.example.com",
            "http://localhost.example.com:80",
            "http://localhost@example.com",
            "http://localhost:80@example.com",
            "http://",
        ] {
            assert!(Config::parse(&format!("url={elsewhere}")).is_err(), "{elsewhere}");
        }
        assert!(Config::parse("server=x.exe").is_err());
        assert!(Config::parse("colour=blue").is_err());
        assert!(Config::parse("# only comments\n# url=http://127.0.0.1:1").is_err());
    }

    #[test]
    fn the_file_wins_over_the_bundled_server_and_nothing_is_written() {
        let dir = std::env::temp_dir().join(format!("eql-chat-config-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bundled = Config::Spawn {
            server: PathBuf::from("llama/llama-server.exe"),
            gguf: PathBuf::from("models/m.gguf"),
            port: None,
            gpu_layers: None,
        };
        assert!(!enabled(&dir, None));
        assert!(read_config(&dir, None).unwrap_err().contains("沒有安裝"));
        assert!(!dir.join(CONFIG_FILE).exists());
        assert!(enabled(&dir, Some(&bundled)));
        assert_eq!(read_config(&dir, Some(&bundled)).unwrap(), bundled);
        std::fs::write(dir.join(CONFIG_FILE), "url=http://127.0.0.1:11434\nmodel=m").unwrap();
        assert!(enabled(&dir, None));
        let remote = Config::Remote { url: "http://127.0.0.1:11434".into(), model: "m".into() };
        assert_eq!(read_config(&dir, Some(&bundled)).unwrap(), remote);
        std::fs::write(dir.join(CONFIG_FILE), "colour=blue").unwrap();
        assert!(read_config(&dir, Some(&bundled)).unwrap_err().contains(CONFIG_FILE));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reply_drops_a_think_block() {
        let body = json!({"choices": [{"message": {"content": "<think>\n</think>\n\n有人要去嗎"}}]});
        assert_eq!(reply_text(&body).unwrap(), "有人要去嗎");
        assert!(reply_text(&json!({"error": "x"})).is_none());
    }

    /// One HTTP exchange with a fake server on a free port.
    #[test]
    fn remote_engine_posts_the_chat_request() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request_line = String::new();
            reader.read_line(&mut request_line).unwrap();
            let mut length = 0usize;
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).unwrap();
                if header.trim().is_empty() {
                    break;
                }
                if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let reply = r#"{"choices":[{"message":{"role":"assistant","content":"大家辛苦了"}}]}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
            (request_line, String::from_utf8(body).unwrap())
        });
        let engine = Local::new(Config::Remote { url: format!("http://127.0.0.1:{port}"), model: "m".into() });
        assert_eq!(engine.complete("sys", &[("gj", "做得好")], "good job all").unwrap(), "大家辛苦了");
        let (request_line, body) = server.join().unwrap();
        assert!(request_line.starts_with("POST /v1/chat/completions"));
        let body: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(body["model"], "m");
        assert_eq!(body["messages"][1]["content"], "gj");
        assert_eq!(body["messages"][2]["role"], "assistant");
        assert_eq!(body["messages"][3]["content"], "good job all");
    }

    #[test]
    fn nobody_listening_is_an_error_not_a_hang() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let engine = Local::new(Config::Remote { url: format!("http://127.0.0.1:{port}"), model: String::new() });
        assert!(engine.complete("sys", &[], "hi there").unwrap_err().contains("連不上"));
    }

    #[test]
    fn a_taken_default_port_is_not_picked() {
        // Something else on this machine may have the port already; that serves as well.
        let _taken = TcpListener::bind((Ipv4Addr::LOCALHOST, DEFAULT_PORT));
        let port = free_port();
        assert!(port != DEFAULT_PORT && port != 0, "{port}");
    }

    #[cfg(unix)]
    #[test]
    fn a_server_that_exits_is_reported_and_forgotten() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let engine = Local::new(Config::Spawn {
            server: PathBuf::from("/bin/false"),
            gguf: PathBuf::from("none.gguf"),
            port: Some(port),
            gpu_layers: None,
        });
        let err = engine.ensure_ready().unwrap_err();
        assert!(err.contains("結束了"), "{err}");
        assert!(engine.child.lock().unwrap().is_none());
        assert!(engine.is_down());
        let missing = Local::new(Config::Spawn {
            server: PathBuf::from("/no/such/llama-server"),
            gguf: PathBuf::from("none.gguf"),
            port: Some(port),
            gpu_layers: None,
        });
        assert!(missing.ensure_ready().unwrap_err().contains("開不了"));
        missing.stop();
        assert!(missing.ensure_ready().unwrap_err().contains("已停止"));
    }
}
