//! The bundled translation setup: the llama-server the installer puts next to the exe,
//! and the one model it downloads on first use.
//!
//! This is the only place that may reach past this machine, and only to fetch `QWEN` from
//! Hugging Face. Chat text never leaves the machine.
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::engine::Config;

/// A model file pinned by commit, size and hash.
#[derive(Clone, Debug)]
pub struct Model {
    pub file: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// bartowski/Qwen2.5-7B-Instruct-GGUF at commit 8911e8a.
pub const QWEN: Model = Model {
    file: "Qwen2.5-7B-Instruct-Q4_K_M.gguf",
    url: "https://huggingface.co/bartowski/Qwen2.5-7B-Instruct-GGUF/resolve/8911e8a47f92bac19d6f5c64a2e2095bd2f7d031/Qwen2.5-7B-Instruct-Q4_K_M.gguf",
    size: 4_683_074_240,
    sha256: "65b8fcd92af6b4fefa935c625d1ac27ea29dcb6ee14589c55a8f115ceaaa1423",
};

/// Where the installer puts llama.cpp, relative to the exe.
pub const LLAMA_DIR: &str = "llama";

fn server_name() -> &'static str {
    if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    }
}

/// The spawn config for the bundled server, if the installer put one next to the exe.
/// The model may still be missing; `download` fetches it.
pub fn bundled(exe_dir: &Path, models_dir: &Path) -> Option<Config> {
    let server = exe_dir.join(LLAMA_DIR).join(server_name());
    server.is_file().then(|| Config::Spawn {
        server,
        gguf: models_dir.join(QWEN.file),
        port: None,
        gpu_layers: None,
    })
}

/// Downloads are allowed only from Hugging Face, or from this machine for tests.
fn allowed(url: &str) -> bool {
    url.starts_with("https://huggingface.co/") || url.starts_with("http://127.0.0.1:")
}

const GB: f64 = 1_000_000_000.0;

pub fn progress_text(done: u64, total: u64) -> String {
    format!("下載翻譯模型 {:.2} / {:.2} GB", done as f64 / GB, total as f64 / GB)
}

/// Why there is no model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownloadError {
    pub text: String,
    /// Everything came down but it is not the pinned file. Trying again fetches several GB for the same answer.
    pub corrupt: bool,
}

impl std::fmt::Display for DownloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl From<String> for DownloadError {
    fn from(text: String) -> Self {
        Self { text, corrupt: false }
    }
}

/// Makes sure `dir/model.file` is there, downloading it if needed.
/// A `.part` file is resumed with a Range request. The hash is checked before the rename,
/// so a finished file is trusted by its size alone on later runs.
/// `progress(done, total)` is called about every 16 MB. Setting `stop` ends the download and keeps the part.
pub fn download(
    model: &Model,
    dir: &Path,
    progress: &mut dyn FnMut(u64, u64),
    stop: &AtomicBool,
) -> Result<PathBuf, DownloadError> {
    let target = dir.join(model.file);
    if std::fs::metadata(&target).map(|meta| meta.len() == model.size).unwrap_or(false) {
        return Ok(target);
    }
    if !allowed(model.url) {
        return Err(format!("不准從這裡下載：{}", model.url).into());
    }
    std::fs::create_dir_all(dir).map_err(|err| format!("建不了 {}：{err}", dir.display()))?;
    let part = dir.join(format!("{}.part", model.file));
    let mut hasher = Sha256::new();
    let mut have = hash_existing(&part, model.size, &mut hasher)?;

    if have < model.size {
        let agent = agent()?;
        let mut request = agent.get(model.url);
        if have > 0 {
            request = request.set("Range", &format!("bytes={have}-"));
        }
        let response = request.call().map_err(|err| format!("下載失敗：{err}"))?;
        let mut out = match response.status() {
            206 => OpenOptions::new().append(true).open(&part),
            200 => {
                // The server ignored the Range header; start over.
                hasher = Sha256::new();
                have = 0;
                File::create(&part)
            }
            code => return Err(format!("下載失敗：伺服器回 {code}").into()),
        }
        .map_err(|err| format!("寫不了 {}：{err}", part.display()))?;
        let mut body = response.into_reader();
        let mut buf = vec![0u8; 1 << 20];
        let mut reported = have;
        progress(have, model.size);
        while have < model.size {
            if stop.load(Ordering::SeqCst) {
                return Err("下載已停止".to_string().into());
            }
            let read = body.read(&mut buf).map_err(|err| format!("下載中斷：{err}"))?;
            if read == 0 {
                break;
            }
            let chunk = &buf[..read.min((model.size - have) as usize)];
            out.write_all(chunk).map_err(|err| format!("寫不了 {}：{err}", part.display()))?;
            hasher.update(chunk);
            have += chunk.len() as u64;
            if have - reported >= 16 << 20 {
                reported = have;
                progress(have, model.size);
            }
        }
        out.flush().map_err(|err| format!("寫不了 {}：{err}", part.display()))?;
        if have < model.size {
            return Err(format!("下載中斷：{}", progress_text(have, model.size)).into());
        }
    }

    let got = hex(&hasher.finalize());
    if got != model.sha256 {
        let _ = std::fs::remove_file(&part);
        let text = format!("下載的模型 hash 不對（{}…），已刪掉壞檔", &got[..12]);
        return Err(DownloadError { text, corrupt: true });
    }
    std::fs::rename(&part, &target).map_err(|err| format!("改不了檔名 {}：{err}", target.display()))?;
    progress(model.size, model.size);
    Ok(target)
}

/// No total timeout: 4.7 GB takes a while. A stalled read still fails after a minute.
fn agent() -> Result<ureq::Agent, String> {
    let builder = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60));
    // Windows' own TLS. Other systems only download from 127.0.0.1 in tests.
    #[cfg(windows)]
    let builder = builder.tls_connector(std::sync::Arc::new(
        ureq::native_tls::TlsConnector::new().map_err(|err| format!("TLS 初始化失敗：{err}"))?,
    ));
    Ok(builder.build())
}

/// Feeds an earlier part file into `hasher` and returns its length. A part longer than the model is dropped.
fn hash_existing(part: &Path, size: u64, hasher: &mut Sha256) -> Result<u64, String> {
    let Ok(mut file) = File::open(part) else {
        return Ok(0);
    };
    let len = file.seek(SeekFrom::End(0)).map_err(|err| err.to_string())?;
    if len > size {
        drop(file);
        let _ = std::fs::remove_file(part);
        return Ok(0);
    }
    file.seek(SeekFrom::Start(0)).map_err(|err| err.to_string())?;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let read = file.read(&mut buf).map_err(|err| format!("讀不了 {}：{err}", part.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(len)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("eql-chat-model-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn leak(text: String) -> &'static str {
        Box::leak(text.into_boxed_str())
    }

    /// Serves `body` once per connection, honouring `Range` only when `ranges` is set.
    /// Returns the URL and the Range headers it saw.
    fn serve(body: Vec<u8>, ranges: bool, connections: usize) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/m.gguf", listener.local_addr().unwrap().port());
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for _ in 0..connections {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut range = String::new();
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    if header.trim().is_empty() {
                        break;
                    }
                    if let Some(value) = header.to_ascii_lowercase().strip_prefix("range:") {
                        range = value.trim().to_string();
                    }
                }
                seen.push(range.clone());
                let start = range
                    .strip_prefix("bytes=")
                    .and_then(|rest| rest.trim_end_matches('-').parse::<usize>().ok())
                    .filter(|_| ranges)
                    .unwrap_or(0);
                let status = if start > 0 { "206 Partial Content" } else { "200 OK" };
                let rest = &body[start..];
                // A client that stops early closes the socket, so write errors are expected.
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", rest.len());
                let _ = stream.write_all(rest);
            }
            seen
        });
        (url, handle)
    }

    fn model_for(body: &[u8], url: String) -> Model {
        Model {
            file: "m.gguf",
            url: leak(url),
            size: body.len() as u64,
            sha256: leak(hex(&Sha256::digest(body))),
        }
    }

    fn body() -> Vec<u8> {
        (0..40_000u32).flat_map(|n| n.to_le_bytes()).collect()
    }

    #[test]
    fn the_pinned_model_comes_from_hugging_face() {
        assert!(allowed(QWEN.url));
        assert!(QWEN.url.ends_with(QWEN.file));
        assert_eq!(QWEN.sha256.len(), 64);
        assert!(!allowed("https://example.com/m.gguf"));
        assert!(!allowed("http://huggingface.co/m.gguf"));
    }

    #[test]
    fn bundled_needs_the_server_next_to_the_exe() {
        let dir = temp_dir("bundled");
        let models = dir.join("models");
        assert!(bundled(&dir, &models).is_none());
        std::fs::create_dir_all(dir.join(LLAMA_DIR)).unwrap();
        std::fs::write(dir.join(LLAMA_DIR).join(server_name()), b"").unwrap();
        let Some(Config::Spawn { server, gguf, port, .. }) = bundled(&dir, &models) else {
            panic!("no bundled config");
        };
        assert_eq!(server, dir.join(LLAMA_DIR).join(server_name()));
        assert_eq!(gguf, models.join(QWEN.file));
        assert_eq!(port, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn downloads_checks_the_hash_and_then_trusts_the_file() {
        let dir = temp_dir("fresh");
        let body = body();
        let (url, server) = serve(body.clone(), true, 1);
        let model = model_for(&body, url);
        let mut calls = Vec::new();
        let path = download(&model, &dir, &mut |done, total| calls.push((done, total)), &AtomicBool::new(false)).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), body);
        assert_eq!(calls.last(), Some(&(model.size, model.size)));
        assert!(!dir.join("m.gguf.part").exists());
        assert_eq!(server.join().unwrap(), vec![String::new()]);
        // No server now: a file of the right size is used as is.
        download(&model, &dir, &mut |_, _| {}, &AtomicBool::new(false)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_part_file_is_resumed_with_a_range() {
        let dir = temp_dir("resume");
        let body = body();
        std::fs::write(dir.join("m.gguf.part"), &body[..1000]).unwrap();
        let (url, server) = serve(body.clone(), true, 1);
        let model = model_for(&body, url);
        let path = download(&model, &dir, &mut |_, _| {}, &AtomicBool::new(false)).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), body);
        assert_eq!(server.join().unwrap(), vec!["bytes=1000-".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_server_that_ignores_range_starts_over() {
        let dir = temp_dir("norange");
        let body = body();
        std::fs::write(dir.join("m.gguf.part"), &body[..1000]).unwrap();
        let (url, server) = serve(body.clone(), false, 1);
        let model = model_for(&body, url);
        let path = download(&model, &dir, &mut |_, _| {}, &AtomicBool::new(false)).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), body);
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wrong_hash_deletes_the_part() {
        let dir = temp_dir("badhash");
        let body = body();
        let (url, server) = serve(body.clone(), true, 1);
        let mut model = model_for(&body, url);
        model.sha256 = leak("0".repeat(64));
        let err = download(&model, &dir, &mut |_, _| {}, &AtomicBool::new(false)).unwrap_err();
        assert!(err.corrupt && err.text.contains("hash"), "{err:?}");
        assert!(!dir.join("m.gguf.part").exists());
        assert!(!dir.join("m.gguf").exists());
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stop_keeps_the_part_and_other_hosts_are_refused() {
        let dir = temp_dir("stop");
        let body = body();
        let (url, server) = serve(body.clone(), true, 1);
        let model = model_for(&body, url);
        let err = download(&model, &dir, &mut |_, _| {}, &AtomicBool::new(true)).unwrap_err();
        assert!(!err.corrupt && err.text.contains("停止"), "{err:?}");
        assert!(dir.join("m.gguf.part").exists());
        server.join().unwrap();
        let elsewhere = Model { url: "https://example.com/m.gguf", ..model };
        assert!(download(&elsewhere, &dir, &mut |_, _| {}, &AtomicBool::new(false)).unwrap_err().text.contains("不准"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
