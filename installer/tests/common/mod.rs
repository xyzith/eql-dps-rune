//! Drives `rebuild.ps1` and the real NSIS installer on Windows, through WSL.
//!
//! Safety: the owner's real EQL DPS is installed on the same Windows. Each `Lab` has its own
//! product name and bundle id, refuses to run anything without them, and cleans up only them.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// The one build.rs looked for.
const POWERSHELL: &str = env!("EQL_POWERSHELL");
const NAME_PREFIX: &str = "EQL DPS Test ";
const ID_PREFIX: &str = "dev.eql.dps.test-";
const ROOT_PREFIX: &str = "eql-dps-fox190-";
const UNINSTALL: &str = r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall";
/// Tauri's own key; the new installer does not write it.
const TAURI: &str = r"HKCU:\Software\eql";

/// The most one helper script may take.
pub const PS_LIMIT: Duration = Duration::from_secs(60);
/// The most one `rebuild.ps1` may take.
pub const REBUILD_LIMIT: Duration = Duration::from_secs(240);
/// The most `Lab::start_app` waits for the app to run.
pub const START_LIMIT: Duration = Duration::from_secs(10);
/// The most one uninstall may take: it may try for 10 seconds for each thing it cannot delete.
const UNINSTALL_LIMIT: Duration = Duration::from_secs(90);
/// How long a fake app runs when nothing closes it: longer than any test can take after starting it,
/// but not for ever, in case the test run is killed before its cleanup.
pub const APP_LIFE: Duration = Duration::from_secs(60 * 60);

static NEXT: AtomicU32 = AtomicU32::new(1);

pub fn unique() -> String {
    format!("{}-{:02}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

// ---- Windows basics ----

/// A path under `/mnt/<drive>`, as Windows writes it.
pub fn win(path: &Path) -> String {
    let rest = path.to_str().unwrap().strip_prefix("/mnt/").expect("a path under /mnt");
    let (drive, rest) = rest.split_once('/').unwrap();
    format!(r"{}:\{}", drive.to_uppercase(), rest.replace('/', r"\"))
}

fn from_win(path: &str) -> PathBuf {
    let (drive, rest) = path.split_once(r":\").unwrap_or_else(|| panic!("not a drive path: {path}"));
    Path::new("/mnt").join(drive.to_lowercase()).join(rest.replace('\\', "/"))
}

/// A PowerShell string literal.
pub fn q(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

#[derive(Debug)]
pub struct Out {
    pub ok: bool,
    pub text: String,
}

/// Runs a PowerShell script (no double quotes in it). The output goes to a file, not a pipe: an
/// app it starts could hold a pipe open.
fn try_ps(script: &str, limit: Duration) -> Result<Out, String> {
    assert!(!script.contains('"'), "double quotes do not survive the command line: {script}");
    let log = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ps-{}.log", unique()));
    let file = File::create(&log).map_err(|e| e.to_string())?;
    // A fake one (fox375_sandbox_skip.rs) also runs where there is no /mnt/c.
    let dir = if Path::new("/mnt/c/").exists() { "/mnt/c/" } else { "/" };
    let mut child = Command::new(POWERSHELL)
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(file.try_clone().map_err(|e| e.to_string())?)
        .stdout(file)
        .spawn()
        .map_err(|e| format!("Windows is not reachable: these tests need WSL on Windows ({POWERSHELL}: {e})"))?;
    let end = Instant::now() + limit;
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => break Some(status),
            None if Instant::now() > end => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    let text = String::from_utf8_lossy(&fs::read(&log).unwrap_or_default()).replace('\r', "");
    let _ = fs::remove_file(&log);
    match status {
        Some(status) => Ok(Out { ok: status.success(), text }),
        None => Err(format!("still running after {limit:?}: {script}\n{text}")),
    }
}

/// Runs a helper script that must succeed; gives back its output.
pub fn ps(script: &str) -> String {
    let script = format!("$ErrorActionPreference = 'Stop'; {script}");
    let out = try_ps(&script, PS_LIMIT).unwrap_or_else(|e| panic!("{e}"));
    assert!(out.ok, "PowerShell failed: {script}\n{}", out.text);
    out.text.trim().to_string()
}

pub fn wait_until(what: &str, limit: Duration, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + limit;
    while !done() {
        assert!(Instant::now() < end, "waited {limit:?} for: {what}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

struct Folders {
    local: PathBuf,
    roaming: PathBuf,
    programs: PathBuf,
}

fn folders() -> &'static Folders {
    static FOLDERS: OnceLock<Folders> = OnceLock::new();
    FOLDERS.get_or_init(|| {
        let text = ps("$env:LOCALAPPDATA; $env:APPDATA; [Environment]::GetFolderPath('Programs')");
        let lines: Vec<PathBuf> = text.lines().map(from_win).collect();
        let [local, roaming, programs] = lines.try_into().expect("three folders");
        assert!(local.is_dir() && roaming.is_dir(), "Windows is not reachable: no {local:?}");
        Folders { local, roaming, programs }
    })
}

pub fn temp() -> PathBuf {
    folders().local.join("Temp")
}

/// Pid and path of each process whose exe is under `dir`.
pub fn processes_in(dir: &Path) -> Vec<(u32, String)> {
    let text = ps(&format!(
        "$d = {} + '\\'; Get-Process | Where-Object {{ $_.Path -and $_.Path.StartsWith($d, 'OrdinalIgnoreCase') }} \
         | ForEach-Object {{ [string]$_.Id + '|' + $_.Path }}",
        q(&win(dir))
    ));
    text.lines()
        .map(|line| line.split_once('|').expect("pid|path"))
        .map(|(pid, path)| (pid.parse().unwrap(), path.to_string()))
        .collect()
}

/// Sets who may open the process.
#[allow(dead_code)]
fn set_access(pid: u32, sddl: &str) {
    // `~` stands for the double quote that `ps` cannot take.
    ps(&format!(
        "$code = '[DllImport(~kernel32.dll~, SetLastError = true)] public static extern IntPtr OpenProcess(uint access, bool inherit, uint pid); \
         [DllImport(~kernel32.dll~)] public static extern bool CloseHandle(IntPtr handle); \
         [DllImport(~advapi32.dll~, SetLastError = true)] public static extern bool SetKernelObjectSecurity(IntPtr handle, uint info, byte[] sd);'; \
         $win = Add-Type -Namespace Fox236 -Name Win -PassThru -MemberDefinition $code.Replace('~', [string][char]34); \
         $sd = New-Object Security.AccessControl.RawSecurityDescriptor '{sddl}'; \
         $bytes = New-Object byte[] $sd.BinaryLength; $sd.GetBinaryForm($bytes, 0); \
         $handle = $win::OpenProcess(0x40000, $false, {pid}); \
         if ($handle -eq [IntPtr]::Zero) {{ throw 'OpenProcess failed' }}; \
         $ok = $win::SetKernelObjectSecurity($handle, 4, $bytes); $null = $win::CloseHandle($handle); \
         if (-not $ok) {{ throw 'SetKernelObjectSecurity failed' }}"
    ));
}

/// While it lives, Windows lists the process but does not give the path of its exe.
#[allow(dead_code)]
pub struct HiddenPath(u32);

#[allow(dead_code)]
impl HiddenPath {
    pub fn new(pid: u32) -> HiddenPath {
        let hidden = HiddenPath(pid);
        // No PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION or PROCESS_VM_READ.
        set_access(pid, "D:(D;;0x1410;;;WD)(A;;GA;;;WD)");
        let seen = ps(&format!("$p = Get-Process -Id {pid}; $p.ProcessName + '|' + $p.Path"));
        assert_eq!(seen, "eql-dps|", "the path can still be read");
        hidden
    }

    pub fn show(&self) {
        set_access(self.0, "D:(A;;GA;;;WD)");
    }
}

impl Drop for HiddenPath {
    fn drop(&mut self) {
        // The lab finds what to close by its path. A failure here must not stop its cleanup.
        let _ = std::panic::catch_unwind(|| self.show());
    }
}

/// The values of a registry key, or `None` when there is no key.
fn reg_values(key: &str) -> Option<BTreeMap<String, String>> {
    let text = ps(&format!(
        "$k = Get-Item -LiteralPath {} -ErrorAction SilentlyContinue; if (-not $k) {{ 'none'; exit 0 }}; \
         'key'; foreach ($n in $k.GetValueNames()) {{ $n + '=' + $k.GetValue($n) }}",
        q(key)
    ));
    let mut lines = text.lines();
    (lines.next() == Some("key"))
        .then(|| lines.filter_map(|l| l.split_once('=')).map(|(k, v)| (k.into(), v.into())).collect())
}

fn sha256(path: &Path) -> String {
    let out = Command::new("sha256sum").arg(path).output().expect("sha256sum");
    assert!(out.status.success(), "sha256sum {path:?}");
    String::from_utf8(out.stdout).unwrap()[..64].to_string()
}

// ---- Fake programs ----

pub struct Fakes {
    /// Two windowless apps that run for `APP_LIFE`, told apart by their bytes.
    pub old_app: Vec<u8>,
    pub new_app: Vec<u8>,
    /// Does nothing: the old version's uninstaller.
    pub noop: Vec<u8>,
}

struct TempFolder(PathBuf);

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Compiles a windowless program whose only class is `class`, with `main` as its Main method.
pub fn fake_exe(exe: &Path, class: &str, main: &str) {
    ps(&format!(
        "Add-Type -OutputType WindowsApplication -OutputAssembly {} -TypeDefinition \
         'public static class {class} {{ public static {main} }}'",
        q(&win(exe))
    ));
}

pub fn fakes() -> &'static Fakes {
    static FAKES: OnceLock<Fakes> = OnceLock::new();
    FAKES.get_or_init(|| {
        let dir = TempFolder(temp().join(format!("{ROOT_PREFIX}{}", unique())));
        fs::create_dir_all(&dir.0).unwrap();
        let build = |class: &str, body: &str| {
            let exe = dir.0.join(format!("{class}.exe"));
            fake_exe(&exe, class, &format!("void Main() {{ {body} }}"));
            fs::read(&exe).unwrap_or_else(|e| panic!("no fake exe {exe:?}: {e}"))
        };
        let run = &format!("System.Threading.Thread.Sleep({});", APP_LIFE.as_millis());
        Fakes { old_app: build("OldApp", run), new_app: build("NewApp", run), noop: build("Noop", "") }
    })
}

/// NSIS as the bundle config names it, fetched once and shared by all tests.
fn nsis_zip(url: &str, hash: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let zip = dir.join(url.rsplit('/').next().unwrap());
    if !zip.exists() || sha256(&zip) != hash {
        // Under its own name, then renamed: other tests do the same at the same time.
        let part = dir.join(format!("nsis-{}.part", unique()));
        let status = Command::new("curl").args(["-fsSL", "-o"]).arg(&part).arg(url).status().expect("curl");
        assert!(status.success(), "could not download {url}");
        assert_eq!(sha256(&part), hash, "{url}");
        fs::rename(&part, &zip).unwrap();
    }
    zip
}

// ---- The real app, built on Windows ----

/// Shared by every test that builds the app, so Rune is compiled once.
const BUILD_PREFIX: &str = "eql-dps-fox208-";
/// A cold build takes about four minutes.
const BUILD_LIMIT: Duration = Duration::from_secs(20 * 60);

/// Runs the real `rebuild.ps1 -BuildOnly` with Windows' own cargo and returns the bytes of the
/// release exe. Only llama.cpp is a fake and the product has a test name; nothing is installed.
/// Cargo's output stays in the Temp folder for the next run.
#[allow(dead_code)]
pub fn release_exe() -> Result<Vec<u8>, String> {
    const PREFIX: &str = "eql-dps-fox253-";
    let lock = File::create(std::env::temp_dir().join(format!("{PREFIX}build.lock"))).unwrap();
    lock.lock().unwrap();
    // Not dropped: that would remove the folder. The space is there because a user name can have one.
    let lab = std::mem::ManuallyDrop::new(Lab {
        name: format!("{NAME_PREFIX}release"),
        id: format!("{ID_PREFIX}release"),
        root: temp().join(format!("{PREFIX}release build")),
        pids: Mutex::default(),
    });
    for entry in fs::read_dir(&lab.root).into_iter().flatten().map(|e| e.unwrap().path()) {
        if entry.file_name().is_some_and(|name| name != "target") {
            let removed = if entry.is_dir() { fs::remove_dir_all(&entry) } else { fs::remove_file(&entry) };
            removed.map_err(|e| format!("cannot remove {entry:?}: {e}"))?;
        }
    }
    lab.fill();
    lab.assert_test_identity();

    let exe = lab.root.join("target/release/eql-dps.exe");
    let _ = fs::remove_file(&exe);
    let script = format!(
        "{}& {} -NoProfile -ExecutionPolicy Bypass -File {} -BuildOnly; if ($LASTEXITCODE -ne 0) {{ exit 1 }}; exit 0",
        lab.own_temp(),
        q(&win(Path::new(POWERSHELL))),
        q(&win(&lab.root.join("rebuild.ps1"))),
    );
    let out = try_ps(&script, BUILD_LIMIT)?;
    let bytes = fs::read(&exe).map_err(|e| format!("no {exe:?}: {e}\n{}", out.text));
    // Keep cargo's output only.
    for dir in [".cache", "temp", "downloads", "target/installer"] {
        let _ = fs::remove_dir_all(lab.root.join(dir));
    }
    if !out.ok {
        return Err(format!("rebuild.ps1 -BuildOnly failed:\n{}", out.text));
    }
    bytes
}

/// Copies the working tree to Windows, makes a debug build of one `what` (`--example x`) of the app
/// there and returns the bytes of `exe` (under `target\debug`). Cargo's output stays in the Temp
/// folder for the next run; the sources do not.
#[allow(dead_code)]
pub fn build_on_windows(what: &str, rustc_args: &str, exe: &str) -> Result<Vec<u8>, String> {
    // One build at a time, also between test runs: they share the folders.
    let lock = File::create(std::env::temp_dir().join(format!("{BUILD_PREFIX}build.lock"))).unwrap();
    lock.lock().unwrap();
    let target = temp().join(format!("{BUILD_PREFIX}target"));
    // The same path each time, so cargo can reuse its output.
    let source = TempFolder(temp().join(format!("{BUILD_PREFIX}src")));
    let _ = fs::remove_dir_all(&source.0);
    copy_sources(&source.0);

    let exe = target.join("debug").join(exe);
    let _ = fs::remove_file(&exe);
    let script = format!(
        "if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {{ $env:Path += ';' + $env:USERPROFILE + '\\.cargo\\bin' }}; \
         Set-Location -LiteralPath {}; $env:CARGO_TARGET_DIR = {}; \
         cargo rustc --locked -p eql-dps {what} -- -C link-arg=/STACK:8388608 {rustc_args}; exit $LASTEXITCODE",
        // A debug build needs more than the 1 MB stack Windows gives by default.
        q(&win(&source.0)),
        q(&win(&target)),
    );
    let out = try_ps(&script, BUILD_LIMIT)?;
    if !out.ok {
        return Err(format!("the app ({what}) does not build on Windows:\n{}", out.text));
    }
    fs::read(&exe).map_err(|e| format!("no {exe:?}: {e}\n{}", out.text))
}

/// Everything git knows or would add. Files get a new write time, so cargo never takes another
/// branch's build for this one.
fn copy_sources(to: &Path) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let out = Command::new("git")
        .args(["ls-files", "-z", "--cached", "--others", "--exclude-standard"])
        .current_dir(root)
        .output()
        .expect("git");
    assert!(out.status.success(), "git ls-files: {}", String::from_utf8_lossy(&out.stderr));
    for name in String::from_utf8(out.stdout).unwrap().split_terminator('\0') {
        // A file deleted but not yet committed is still listed.
        let Ok(bytes) = fs::read(root.join(name)) else { continue };
        let file = to.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }
}

/// A test's own folder on Windows, for an app it runs. Dropping it ends what runs from it and
/// removes it.
#[allow(dead_code)]
pub struct RunFolder(pub PathBuf);

#[allow(dead_code)]
impl RunFolder {
    pub fn new(prefix: &str) -> RunFolder {
        let folder = RunFolder(temp().join(format!("{prefix}{}", unique())));
        fs::create_dir_all(&folder.0).unwrap();
        folder
    }
}

impl Drop for RunFolder {
    fn drop(&mut self) {
        // By folder, not only by pid: it holds nothing but the test's own exe. The names come first
        // because reading the path of every process can take over a minute on a busy machine.
        let stop = format!(
            "$d = {} + '\\'; Get-Process eql-dps,overlay_probe -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -and $_.Path.StartsWith($d, 'OrdinalIgnoreCase') }} \
             | Stop-Process -Force",
            q(&win(&self.0))
        );
        let _ = try_ps(&stop, Duration::from_secs(30));
        // Windows keeps the exe locked for a moment after the process ends.
        for _ in 0..50 {
            if fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        eprintln!("left behind: {:?}", self.0);
    }
}

// ---- One test's copy of the repo and its product on Windows ----

pub type Tree = BTreeMap<String, Vec<u8>>;

/// Every file under `dir` with its bytes.
pub fn tree(dir: &Path) -> Tree {
    fn walk(top: &Path, dir: &Path, out: &mut Tree) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        for entry in entries.map(|e| e.unwrap().path()) {
            if entry.is_dir() {
                walk(top, &entry, out);
            } else {
                let name = entry.strip_prefix(top).unwrap().to_str().unwrap().to_string();
                out.insert(name, fs::read(&entry).unwrap());
            }
        }
    }
    let mut out = Tree::new();
    walk(dir, dir, &mut out);
    out
}

/// The number in a file, once it is written.
fn read_number(file: &Path) -> Option<i64> {
    fs::read_to_string(file).ok()?.parse().ok()
}

pub struct Lab {
    name: String,
    id: String,
    root: PathBuf,
    /// Every pid the app was seen to run as.
    pids: Mutex<BTreeSet<u32>>,
}

impl Lab {
    /// A lab whose app is `new_app`.
    pub fn new() -> Lab {
        Lab::with_app(&fakes().new_app)
    }

    /// Copies the repo to a Windows temp folder, under a test identity.
    /// The app is `exe` and llama.cpp is version 1.
    pub fn with_app(exe: &[u8]) -> Lab {
        let tag = unique();
        let lab = Lab {
            name: format!("{NAME_PREFIX}{tag}"),
            id: format!("{ID_PREFIX}{tag}"),
            root: temp().join(format!("{ROOT_PREFIX}{tag}")),
            pids: Mutex::default(),
        };
        lab.fill();
        fs::create_dir_all(lab.root.join("stub")).unwrap();
        // `cargo` for rebuild.ps1: no Rune build, just the fake app.
        let stub = "@echo off\r\n\
            >>\"%~dp0args.txt\" echo %*\r\n\
            if not exist \"%~dp0..\\target\\release\" mkdir \"%~dp0..\\target\\release\"\r\n\
            copy /y \"%~dp0app.exe\" \"%~dp0..\\target\\release\\eql-dps.exe\" >nul\r\n";
        fs::write(lab.root.join("stub/cargo.cmd"), stub).unwrap();
        lab.set_app(exe);
        lab
    }

    /// Copies the repo into the lab's folder and gives the copy the lab's identity, NSIS and
    /// llama.cpp version 1.
    fn fill(&self) {
        // All of it: the installer may take files from anywhere in the repo.
        copy_sources(&self.root);
        for dir in ["downloads", ".cache", "temp"] {
            fs::create_dir_all(self.root.join(dir)).unwrap();
        }
        let mut bundle = self.bundle();
        let text = |v: &Value| v.as_str().expect("a string in bundle.json").to_string();
        let (url, hash) = (text(&bundle["nsis"]["url"]), text(&bundle["nsis"]["sha256"]));
        let zip = nsis_zip(&url, &hash);
        fs::copy(&zip, self.root.join(".cache").join(zip.file_name().unwrap())).unwrap();
        bundle["name"] = json!(self.name);
        bundle["id"] = json!(self.id);
        self.write_bundle(&bundle);
        self.set_llama(1);
    }

    fn bundle(&self) -> Value {
        serde_json::from_slice(&fs::read(self.root.join("installer/bundle.json")).unwrap()).expect("bundle.json")
    }

    fn write_bundle(&self, bundle: &Value) {
        fs::write(self.root.join("installer/bundle.json"), serde_json::to_vec_pretty(bundle).unwrap()).unwrap();
    }

    /// The exe the next build makes.
    pub fn set_app(&self, exe: &[u8]) {
        fs::write(self.root.join("stub/app.exe"), exe).unwrap();
    }

    /// The llama.cpp download of the next build: `llama-server.exe` and `ggml-<version>.dll`.
    pub fn set_llama(&self, version: u32) {
        let files = self.root.join(format!("downloads/{version}"));
        let zip = self.root.join(format!("downloads/llama-fake-{version}.zip"));
        fs::create_dir_all(&files).unwrap();
        for (name, bytes) in llama(version) {
            fs::write(files.join(name), bytes).unwrap();
        }
        ps(&format!(
            "Add-Type -AssemblyName System.IO.Compression.FileSystem; \
             [IO.Compression.ZipFile]::CreateFromDirectory({}, {})",
            q(&win(&files)),
            q(&win(&zip))
        ));
        let mut bundle = self.bundle();
        bundle["llama"] = json!({
            "url": format!("file:///{}", win(&zip).replace('\\', "/")),
            "sha256": sha256(&zip),
        });
        self.write_bundle(&bundle);
    }

    /// The config expects another hash than the download has.
    pub fn break_llama_hash(&self) {
        let mut bundle = self.bundle();
        bundle["llama"]["sha256"] = json!("0".repeat(64));
        self.write_bundle(&bundle);
    }

    /// The next installer cannot pass its folder on to the script that closes the app, as when its
    /// plugin folder is gone. That script then sees only this test run's apps, never the real one.
    #[allow(dead_code)]
    pub fn lose_install_dir_in_stop_app(&self) {
        let nsi = self.root.join("installer/eql-dps.nsi");
        let mut text = fs::read_to_string(&nsi).unwrap();
        let tests = format!("Where-Object {{ $$_.Path -like '*DPS Test {}-*' }}", std::process::id());
        let list = "Get-Process eql-dps,llama-server -ErrorAction SilentlyContinue | ";
        for (from, to) in [
            ("t \"EQL_INSTALL_DIR\"", "t \"EQL_UNUSED\""),
            (list, &format!("{list}{tests} | ")),
        ] {
            assert_eq!(text.matches(from).count(), 1, "in eql-dps.nsi: {from}");
            text = text.replace(from, to);
        }
        fs::write(nsi, text).unwrap();
    }

    /// Nothing runs before this: the config has the test identity, and the scripts take it from
    /// there instead of naming the real product or killing by process name.
    fn assert_test_identity(&self) {
        let bundle = self.bundle();
        assert!(self.name.starts_with(NAME_PREFIX) && self.id.starts_with(ID_PREFIX));
        assert_eq!(bundle["name"], json!(self.name), "not the test identity: refusing to run");
        assert_eq!(bundle["id"], json!(self.id), "not the test identity: refusing to run");
        let mut scripts = vec![self.root.join("rebuild.ps1")];
        scripts.extend(fs::read_dir(self.root.join("installer")).unwrap().map(|e| e.unwrap().path()));
        for script in scripts {
            let comment = match script.extension().and_then(|e| e.to_str()) {
                Some("ps1") => "#",
                Some("nsi" | "nsh") => ";",
                _ => continue,
            };
            let text = String::from_utf8_lossy(&fs::read(&script).unwrap()).to_lowercase();
            for line in text.trim_start_matches('\u{feff}').lines().filter(|l| !l.trim_start().starts_with(comment)) {
                for bad in ["eql dps", "dev.eql.dps", "taskkill /im", "taskkill.exe /im", "stop-process -name"] {
                    assert!(
                        !line.contains(bad),
                        "{script:?} has `{bad}` outside a comment and could touch the real app; refusing to run: {line}"
                    );
                }
            }
        }
    }

    // Where things are on Windows.

    pub fn install_dir(&self) -> PathBuf {
        folders().local.join(&self.name)
    }

    pub fn settings_dir(&self) -> PathBuf {
        folders().roaming.join(&self.id)
    }

    pub fn data_dir(&self) -> PathBuf {
        folders().local.join(&self.id)
    }

    pub fn shortcut(&self) -> PathBuf {
        folders().programs.join(format!("{}.lnk", self.name))
    }

    pub fn unpacked_llama(&self) -> PathBuf {
        self.root.join("target/installer/llama")
    }

    pub fn setups(&self) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir(self.root.join("target/installer")) else { return Vec::new() };
        entries.map(|e| e.unwrap().path()).filter(|p| p.to_str().unwrap().ends_with("-setup.exe")).collect()
    }

    pub fn uninstall_key(&self) -> Option<BTreeMap<String, String>> {
        reg_values(&format!(r"{UNINSTALL}\{}", self.name))
    }

    pub fn tauri_key(&self) -> Option<BTreeMap<String, String>> {
        reg_values(&format!(r"{TAURI}\{}", self.name))
    }

    // Actions.

    /// Runs `rebuild.ps1` as the owner does, with the stub `cargo` first on PATH.
    pub fn rebuild(&self, args: &str) -> Out {
        self.rebuild_after("", args)
    }

    /// The same while something else (an antivirus, say) has a file of the install open.
    pub fn rebuild_with_open_file(&self, file: &str, args: &str) -> Out {
        let file = q(&win(&self.install_dir().join(file)));
        self.rebuild_after(&format!("$open = [IO.File]::Open({file}, 'Open', 'Read', 'Read'); "), args)
    }

    /// The same, but the file is closed again 3 seconds after the new llama.cpp is unpacked.
    pub fn rebuild_with_briefly_open_file(&self, file: &str, args: &str) -> Out {
        let dir = self.install_dir();
        let (file, unpacked) = (q(&win(&dir.join(file))), q(&win(&dir.join("llama.new/llama-server.exe"))));
        self.rebuild_after(
            &format!(
                "$open = [IO.File]::Open({file}, 'Open', 'Read', 'Read'); \
                 $closer = [PowerShell]::Create().AddScript({{ param($open, $unpacked) \
                 while (-not (Test-Path $unpacked)) {{ Start-Sleep -Milliseconds 50 }}; \
                 Start-Sleep 3; $open.Close() }}).AddArgument($open).AddArgument({unpacked}); \
                 [void]$closer.BeginInvoke(); "
            ),
            args,
        )
    }

    /// Updates while the installed exe is open, so it can be read and run but not written. `app` is
    /// the installed app's pid: the installer closes it right before it writes the exe, so its end
    /// is the moment to count from. The exe is closed `hold` after it, or only after the update
    /// (`None`). Also gives how long the installer went on after the app's end.
    #[allow(dead_code)]
    pub fn rebuild_with_exe_in_use(&self, app: u32, hold: Option<Duration>) -> (Out, Duration) {
        let exe = q(&win(&self.install_dir().join("eql-dps.exe")));
        let took = self.root.join(format!("took-{}.txt", unique()));
        let close = hold.map(|hold| format!("Start-Sleep -Milliseconds {}; $open.Close(); ", hold.as_millis()));
        let before = format!(
            // As the message is Chinese and the console may have another code page.
            "[Console]::OutputEncoding = New-Object Text.UTF8Encoding $false; \
             $open = [IO.File]::Open({exe}, 'Open', 'Read', 'Read'); \
             $app = [Diagnostics.Process]::GetProcessById({app}); $null = $app.Handle; \
             $watch = [PowerShell]::Create().AddScript({{ param($open, $app, $setup, $took) \
             while (-not ($p = Get-Process -Name $setup -ErrorAction SilentlyContinue)) {{ Start-Sleep -Milliseconds 50 }}; \
             $null = $p.Handle; $app.WaitForExit(); {}$p.WaitForExit(); \
             [IO.File]::WriteAllText($took, [string][int]($p.ExitTime - $app.ExitTime).TotalMilliseconds) \
             }}).AddArgument($open).AddArgument($app).AddArgument({}).AddArgument({}); \
             $watching = $watch.BeginInvoke(); ",
            close.unwrap_or_default(),
            q(&format!("{}_*-setup", self.name)),
            q(&win(&took)),
        );
        let out = self.rebuild_between(&before, "", "[void]$watching.AsyncWaitHandle.WaitOne(10000); $open.Close(); ");
        let took = read_number(&took).unwrap_or_else(|| panic!("the installer was not seen to run:\n{}", out.text));
        (out, Duration::from_millis(took.try_into().expect("the installer ended before the app")))
    }

    fn rebuild_after(&self, before: &str, args: &str) -> Out {
        self.rebuild_between(before, args, "")
    }

    fn rebuild_between(&self, before: &str, args: &str, after: &str) -> Out {
        self.assert_test_identity();
        // Exit codes are cut to 8 bits on the way to Linux, so only 0 or 1 leaves.
        let script = format!(
            "$ErrorActionPreference = 'Stop'; {}{before}$env:Path = {} + ';' + $env:Path; \
             & {} -NoProfile -ExecutionPolicy Bypass -File {} {args}; $code = $LASTEXITCODE; \
             {after}if ($code -ne 0) {{ exit 1 }}; exit 0",
            self.own_temp(),
            q(&win(&self.root.join("stub"))),
            q(&win(Path::new(POWERSHELL))),
            q(&win(&self.root.join("rebuild.ps1"))),
        );
        try_ps(&script, REBUILD_LIMIT).unwrap_or_else(|e| panic!("rebuild.ps1 {args}: {e}"))
    }

    pub fn rebuild_ok(&self, args: &str) {
        let out = self.rebuild(args);
        assert!(out.ok, "rebuild.ps1 {args} failed:\n{}", out.text);
    }

    /// Gives what runs after it a temp folder of its own. NSIS can hand two installers started at the
    /// same time the same plugin folder in a shared one, and the first to finish deletes it.
    fn own_temp(&self) -> String {
        format!("$env:TEMP = $env:TMP = {}; ", q(&win(&self.root.join("temp"))))
    }

    pub fn cargo_args(&self) -> String {
        fs::read_to_string(self.root.join("stub/args.txt")).unwrap_or_default()
    }

    fn run_exe(&self, exe: &Path, args: &str) {
        self.assert_test_identity();
        let code = ps(&format!(
            "{}$p = Start-Process -FilePath {} -ArgumentList {} -PassThru; $null = $p.Handle; \
             if (-not $p.WaitForExit(50000)) {{ $p.Kill(); throw 'still running' }}; $p.ExitCode",
            self.own_temp(),
            q(&win(exe)),
            q(args)
        ));
        assert_eq!(code, "0", "{exe:?} {args}");
    }

    /// Runs the one built installer, silently.
    pub fn setup(&self, args: &str) {
        let setups = self.setups();
        assert_eq!(setups.len(), 1, "one installer: {setups:?}");
        self.run_exe(&setups[0], &format!("/S {args}"));
    }

    /// Uninstalls and waits for the end: with `_?=` it does not go on in a copy of itself (and
    /// leaves `uninstall.exe` behind).
    pub fn uninstall_and_wait(&self, args: &str) {
        let dir = self.install_dir();
        self.run_exe(&dir.join("uninstall.exe"), &format!("/S {args} _?={}", win(&dir)));
    }

    /// Uninstalls as Windows does; returns before it is done.
    pub fn uninstall(&self, args: &str) {
        self.run_exe(&self.install_dir().join("uninstall.exe"), &format!("/S {args}"));
    }

    /// Uninstalls, waits for the end and gives the exit code. Runs a copy with `_?=`, as the
    /// uninstaller does by itself, so `uninstall.exe` can be deleted too.
    #[allow(dead_code)]
    pub fn uninstall_to_end(&self, args: &str) -> i32 {
        self.uninstall_copy(args, None).0
    }

    /// The same while a file of the install is open and cannot be deleted. It is closed `hold` after
    /// the start, or at the end of the uninstall (`None`). Also gives whether it was open to the end.
    #[allow(dead_code)]
    pub fn uninstall_with_open_file(&self, args: &str, file: &str, hold: Option<Duration>) -> (i32, bool) {
        self.uninstall_copy(args, Some((file, hold.unwrap_or(UNINSTALL_LIMIT))))
    }

    fn uninstall_copy(&self, args: &str, open: Option<(&str, Duration)>) -> (i32, bool) {
        self.assert_test_identity();
        let dir = self.install_dir();
        let exe = self.root.join(format!("temp/uninstall-{}.exe", unique()));
        fs::copy(dir.join("uninstall.exe"), &exe).expect("the installed uninstaller");
        // The script itself holds the file, so it cannot stay open after the script. `clean` finds
        // a script that hangs by the test root in it.
        let (open, hold) = match open {
            Some((file, hold)) => {
                let file = q(&win(&dir.join(file)));
                (format!("$open = [IO.File]::Open({file}, 'Open', 'Read', 'Read'); "), hold)
            }
            None => ("$open = $null; ".to_string(), Duration::ZERO),
        };
        let script = format!(
            "$ErrorActionPreference = 'Stop'; {}{open}\
             $p = Start-Process -FilePath {} -ArgumentList {} -PassThru; $null = $p.Handle; \
             $ended = $p.WaitForExit({}); if ($open) {{ $open.Close() }}; \
             if (-not $p.WaitForExit({})) {{ $p.Kill(); throw 'still running' }}; \
             [string]$p.ExitCode + '|' + $ended",
            self.own_temp(),
            q(&win(&exe)),
            q(&format!("/S {args} _?={}", win(&dir))),
            hold.as_millis(),
            UNINSTALL_LIMIT.as_millis(),
        );
        let out = try_ps(&script, 2 * UNINSTALL_LIMIT + PS_LIMIT).unwrap_or_else(|e| panic!("uninstall {args}: {e}"));
        assert!(out.ok, "uninstall {args}:\n{}", out.text);
        let (code, ended) = out.text.trim().split_once('|').expect("code|ended");
        (code.parse().unwrap(), ended == "True")
    }

    /// Starts the installed app; gives its pid. The PowerShell that starts it stays until the app
    /// ends, to write its exit code down.
    pub fn start_app(&self) -> u32 {
        self.assert_test_identity();
        let exe = self.install_dir().join("eql-dps.exe");
        let started = self.root.join(format!("app-{}.pid", unique()));
        let script = format!(
            "$ErrorActionPreference = 'Stop'; $p = Start-Process -FilePath {} -PassThru; $null = $p.Handle; \
             [IO.File]::WriteAllText({}, $p.Id); $p.WaitForExit(); \
             [IO.File]::WriteAllText({} + $p.Id + '.exit', $p.ExitCode)",
            q(&win(&exe)),
            q(&win(&started)),
            q(&win(&self.root.join("app-"))),
        );
        let watcher = std::thread::spawn(move || try_ps(&script, APP_LIFE + PS_LIMIT));
        let mut pid = None;
        wait_until("the app's pid", PS_LIMIT, || {
            // Before the read, so a pid written just before the end is not missed.
            let ended = watcher.is_finished();
            pid = read_number(&started);
            pid.is_some() || ended
        });
        let pid = pid.unwrap_or_else(|| panic!("the app did not start: {:?}", watcher.join())) as u32;
        self.remember_pid(pid);
        wait_until("the app to start", START_LIMIT, || self.check_app_running(pid).is_ok());
        pid
    }

    /// The cleanup also closes the app by this pid, in case Windows does not give its path then.
    pub fn remember_pid(&self, pid: u32) {
        self.pids.lock().unwrap().insert(pid);
    }

    /// Another lab with the same identity: dropping it cleans up the same things once more.
    #[allow(dead_code)]
    pub fn same_identity(&self) -> Lab {
        Lab { name: self.name.clone(), id: self.id.clone(), root: self.root.clone(), pids: Mutex::default() }
    }

    /// Every folder of this identity on Windows.
    pub fn dirs(&self) -> [PathBuf; 4] {
        [self.root.clone(), self.install_dir(), self.settings_dir(), self.data_dir()]
    }

    /// Pids of the app running from the install folder.
    pub fn app_pids(&self) -> Vec<u32> {
        let exe = win(&self.install_dir().join("eql-dps.exe"));
        let all = processes_in(&self.install_dir());
        let pids: Vec<u32> =
            all.into_iter().filter(|(_, path)| path.eq_ignore_ascii_case(&exe)).map(|(pid, _)| pid).collect();
        self.pids.lock().unwrap().extend(&pids);
        pids
    }

    /// Whether the app started as `pid` still runs, and no other from the install folder.
    /// Windows sometimes does not give the path of a running process, so no path is not taken for
    /// "not running". With another name or path the pid went to another program if the app's exit
    /// code is there; if not, the process is alive and is not called ended.
    pub fn check_app_running(&self, pid: u32) -> Result<(), String> {
        let found = ps(&format!(
            "$exe = {}; $p = Get-Process -Id {pid} -ErrorAction SilentlyContinue; \
             $exited = $false; try {{ $exited = $p.HasExited }} catch {{ }}; \
             if (-not $p -or $exited) {{ 'ended'; exit 0 }}; \
             if ($p.ProcessName -ne 'eql-dps' -or ($p.Path -and $p.Path -ne $exe)) {{ 'elsewhere ' + $p.ProcessName + ' [' + $p.Path + ']'; exit 0 }}; \
             Get-Process eql-dps -ErrorAction SilentlyContinue | Where-Object {{ $_.Id -ne {pid} -and $_.Path -eq $exe }} \
             | ForEach-Object {{ $_.Id }}",
            q(&win(&self.install_dir().join("eql-dps.exe")))
        ));
        let exit = self.root.join(format!("app-{pid}.exit"));
        if found.is_empty() {
            return Ok(());
        }
        if let Some(process) = found.strip_prefix("elsewhere ") {
            if read_number(&exit).is_none() {
                return Err(format!("pid {pid} is alive, but is not the app of the install folder: {process}"));
            }
        } else if found != "ended" {
            return Err(format!("the app with pid {pid} runs, but so do others: {found}"));
        }
        // The exit code is written just after the end.
        for _ in 0..50 {
            if let Some(code) = read_number(&exit) {
                return Err(format!("the app with pid {pid}: 行程已結束, exit code {code}"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err(format!("the app with pid {pid}: 行程已結束, exit code unknown"))
    }

    /// Settings, a downloaded model and the old version's browser data, as an earlier run left them.
    pub fn seed_data(&self) -> Data {
        let settings = [
            ("log-path.txt", r"C:\Games\Logs\eqlog_Rowan_freeport.txt"),
            ("always-on-top.txt", "1"),
            ("look.json", r#"{"opacity":0.5}"#),
        ];
        let local = [("models/fake-model.gguf", "a large model"), ("EBWebView/Local State", "{}")];
        for (dir, files) in [(self.settings_dir(), &settings[..]), (self.data_dir(), &local[..])] {
            for (name, text) in files {
                let file = dir.join(name);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, text).unwrap();
            }
        }
        self.data()
    }

    pub fn data(&self) -> Data {
        Data { settings: tree(&self.settings_dir()), local: tree(&self.data_dir()) }
    }

    /// What the Tauri installer leaves: files, uninstall entry and its own key.
    pub fn fake_tauri_install(&self) {
        self.assert_test_identity();
        let dir = self.install_dir();
        fs::create_dir_all(dir.join("llama")).unwrap();
        fs::write(dir.join("eql-dps.exe"), &fakes().old_app).unwrap();
        fs::write(dir.join("uninstall.exe"), &fakes().noop).unwrap();
        for (name, bytes) in llama(0) {
            fs::write(dir.join("llama").join(name), bytes).unwrap();
        }
        let path = win(&dir);
        let set = |key: &str, values: &[(&str, String)]| {
            let mut script = format!("$k = {}; $null = New-Item -Path $k -Force; ", q(key));
            for (name, value) in values {
                // `[char]34` is the double quote this command line cannot hold.
                let value = q(value).replace('"', "' + [char]34 + '");
                script += &format!("$null = New-ItemProperty -LiteralPath $k -Name {} -Value ({value}); ", q(name));
            }
            ps(&script);
        };
        set(
            &format!(r"{UNINSTALL}\{}", self.name),
            &[
                ("MainBinaryName", "eql-dps.exe".into()),
                ("DisplayName", self.name.clone()),
                ("DisplayVersion", "0.1.0".into()),
                ("Publisher", "eql".into()),
                ("InstallLocation", format!("\"{path}\"")),
                ("UninstallString", format!("\"{path}\\uninstall.exe\"")),
            ],
        );
        set(&format!(r"{TAURI}\{}", self.name), &[("(default)", path), ("Installer Language", "1033".into())]);
    }

    /// Removes this identity's processes, registry keys, shortcut and folders, nothing else.
    /// Gives what is left.
    fn clean(&self) -> Result<(), String> {
        assert!(self.name.len() > NAME_PREFIX.len() && self.id.len() > ID_PREFIX.len());
        let dirs = self.dirs();
        let keys = [format!(r"{UNINSTALL}\{}", self.name), format!(r"{TAURI}\{}", self.name)];
        let pids: Vec<_> = self.pids.lock().unwrap().iter().map(u32::to_string).collect();
        // By exe path; a script that hangs is found by the test root in its command line.
        // Then by pid, for an app whose path Windows does not give. The pid may have gone to another
        // program, even the real app, so one with another name or a path elsewhere is left alone.
        // `Kill`, because `Stop-Process` is denied when the process may not be queried.
        let script = format!(
            "$r = {} + '\\'; $i = {} + '\\'; \
             Get-CimInstance Win32_Process | Where-Object {{ $_.ProcessId -ne $PID -and ( \
               ($_.ExecutablePath -and ($_.ExecutablePath.StartsWith($r, 'OrdinalIgnoreCase') -or $_.ExecutablePath.StartsWith($i, 'OrdinalIgnoreCase'))) \
               -or ($_.CommandLine -and $_.CommandLine.Contains($r))) }} \
             | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }}; \
             foreach ($n in @({})) {{ $p = Get-Process -Id $n -ErrorAction SilentlyContinue; \
               if ($p.ProcessName -eq 'eql-dps' -and (-not $p.Path -or $p.Path.StartsWith($r, 'OrdinalIgnoreCase') -or $p.Path.StartsWith($i, 'OrdinalIgnoreCase'))) \
               {{ try {{ $p.Kill() }} catch {{ }} }} }}; \
             foreach ($k in {}, {}) {{ if (Test-Path -LiteralPath $k) {{ Remove-Item -LiteralPath $k -Recurse -Force }} }}; exit 0",
            q(&win(&dirs[0])),
            q(&win(&dirs[1])),
            pids.join(","),
            q(&keys[0]),
            q(&keys[1]),
        );
        let out = try_ps(&script, Duration::from_secs(60))?;
        let _ = fs::remove_file(self.shortcut());
        // A killed exe stays locked for a moment.
        let end = Instant::now() + Duration::from_secs(15);
        loop {
            for dir in &dirs {
                let _ = fs::remove_dir_all(dir);
            }
            let left: Vec<_> = dirs.iter().chain([&self.shortcut()]).filter(|p| p.exists()).cloned().collect();
            if left.is_empty() && out.ok {
                return Ok(());
            }
            if Instant::now() > end {
                return Err(format!("left on Windows: {left:?}\n{}", out.text));
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        if let Err(e) = self.clean() {
            if std::thread::panicking() {
                eprintln!("cleanup of {}: {e}", self.name);
            } else {
                panic!("cleanup of {}: {e}", self.name);
            }
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Data {
    pub settings: Tree,
    pub local: Tree,
}

/// The files of a fake llama.cpp; each version has a file the others do not.
pub fn llama(version: u32) -> Tree {
    Tree::from([
        ("llama-server.exe".to_string(), format!("fake llama-server {version}").into_bytes()),
        (format!("ggml-{version}.dll"), format!("fake ggml {version}").into_bytes()),
    ])
}
