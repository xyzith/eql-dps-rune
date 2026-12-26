//! FOX-253: which servers `chat-engine.txt` may name, and what happens to a broken model download.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use eql_chat::engine::{read_config, Config, CONFIG_FILE};
use eql_chat::model::{download, Model};

struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("eql-fox253-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }

    fn files(&self) -> Vec<String> {
        let entries = std::fs::read_dir(&self.0).unwrap();
        entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Reads a `chat-engine.txt` that names `url`. Nothing is contacted.
fn read(dir: &Temp, url: &str) -> Result<Config, String> {
    std::fs::write(dir.0.join(CONFIG_FILE), format!("url={url}\nmodel=fake-model\n")).unwrap();
    read_config(&dir.0, None)
}

#[test]
fn a_url_that_only_looks_local_is_refused_fox253_ac6() {
    let dir = Temp::new("refused");
    let accepted: Vec<&str> = [
        "http://127.0.0.1.example.com",
        "http://localhost.example.com:80",
        "http://localhost@example.com",
        "http://127.0.0.1@example.com",
        "http://localhost:80@example.com",
        "http://example.com",
    ]
    .into_iter()
    .filter(|url| match read(&dir, url) {
        Ok(_) => true,
        Err(err) => {
            assert!(err.contains("只能") && err.contains("這台電腦"), "{url}: the reason is: {err}");
            false
        }
    })
    .collect();
    assert_eq!(accepted, [""; 0], "accepted, so chat would be sent there");
}

#[test]
fn a_server_on_this_computer_still_works_fox253_ac6() {
    let dir = Temp::new("accepted");
    for url in ["http://127.0.0.1:11434", "http://localhost:11434"] {
        let config = read(&dir, url).unwrap_or_else(|err| panic!("{url}: {err}"));
        assert_eq!(config, Config::Remote { url: url.to_string(), model: "fake-model".to_string() });
    }
}

#[test]
fn a_model_with_the_wrong_hash_is_deleted_with_the_reason_fox253_ac11() {
    let dir = Temp::new("hash");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/fake.gguf", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap() > 2 {
            line.clear();
        }
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\nConnection: close\r\n\r\nbad model").unwrap();
    });
    let model = Model { file: "fake.gguf", url: url.leak(), size: 9, sha256: "0000" };

    let err = download(&model, &dir.0, &mut |_, _| {}, &AtomicBool::new(false)).expect_err("the hash is wrong").to_string();

    server.join().unwrap();
    assert_eq!(dir.files(), [""; 0], "the bad file is gone");
    assert!(err.contains("hash") && err.contains("刪"), "the reason: {err}");
    let promised = err.replace("不會重新下載", "").contains("會重新下載");
    assert!(!promised, "it must not promise another download: {err}");
}
