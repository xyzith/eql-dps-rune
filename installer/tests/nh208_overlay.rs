//! NH-208: what Windows itself says about the app's window: no frame, and clicks passing through.
//! Builds app/examples/overlay_probe.rs with Windows' cargo and measures its window from PowerShell.
//!
//! Safety: runs only its own exe, from its own folder, with its own settings and logs. It ends only
//! what runs from that folder, and never touches the mouse or keyboard.

#[allow(dead_code)]
mod common;

use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use common::{processes_in, ps, q, temp, try_ps, unique, win, TempFolder};

const PREFIX: &str = "eql-dps-nh208-";
/// A cold build takes about four minutes.
const BUILD_LIMIT: Duration = Duration::from_secs(20 * 60);
const WINDOW_LIMIT: Duration = Duration::from_secs(20);

const WS_EX_TOPMOST: u32 = 0x8;
const WS_EX_TRANSPARENT: u32 = 0x20;

/// Prints the window of process `$Id` as `name=value` lines, or nothing while it has none.
const MEASURE: &str = r#"param([uint32]$Id)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System; using System.Runtime.InteropServices;
public struct Box { public int L, T, R, B; }
public struct Spot { public int X, Y; }
public static class Win {
  [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out Box r);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out Box r);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref Spot p);
  [DllImport("user32.dll")] public static extern IntPtr GetWindowLongPtrW(IntPtr h, int i);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out int v, int n);
  public delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(Each e, IntPtr l);
  public static IntPtr Find(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint owner; GetWindowThreadProcessId(h, out owner);
      Box c; GetClientRect(h, out c);
      if (owner != pid || !IsWindowVisible(h) || c.R <= 300) return true;
      found = h; return false;
    }, IntPtr.Zero);
    return found;
  }
  public static string Look(IntPtr h) {
    Box w, c; Spot o = new Spot(); int drawn;
    if (!GetWindowRect(h, out w) || !GetClientRect(h, out c) || !ClientToScreen(h, ref o)) return "";
    // DWMWA_NCRENDERING_ENABLED: whether DWM draws the border and the shadow.
    if (DwmGetWindowAttribute(h, 1, out drawn, 4) != 0) return "";
    return String.Format("window={0},{1},{2},{3}\nclient={4},{5},{6},{7}\ndwm={8}\nex={9}",
      w.L, w.T, w.R - w.L, w.B - w.T, o.X, o.Y, c.R, c.B, drawn, (uint)(long)GetWindowLongPtrW(h, -20));
  }
}
'@
[void][Win]::SetProcessDpiAwarenessContext([IntPtr]-4)
$h = [Win]::Find($Id)
if ($h -ne [IntPtr]::Zero) { [Win]::Look($h) }
"#;

#[derive(Debug, Clone, PartialEq)]
struct Look {
    /// `x,y,width,height` on the screen.
    window: String,
    client: String,
    dwm_draws_frame: bool,
    ex_style: u32,
}

impl Look {
    fn read(text: &str) -> Option<Look> {
        let value = |name: &str| text.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix('='));
        Some(Look {
            window: value("window")?.into(),
            client: value("client")?.into(),
            dwm_draws_frame: value("dwm")? != "0",
            ex_style: value("ex")?.parse().unwrap(),
        })
    }

    fn has(&self, style: u32) -> bool {
        self.ex_style & style != 0
    }

    fn has_no_frame(&self) -> bool {
        self.window == self.client && !self.dwm_draws_frame
    }
}

/// Copies the working tree to Windows, builds the probe there and returns the exe's bytes. Cargo's
/// output stays in the Temp folder for the next run; the sources do not.
fn probe() -> &'static [u8] {
    static PROBE: OnceLock<Result<Vec<u8>, String>> = OnceLock::new();
    // A failed build fails each test, without building again.
    PROBE.get_or_init(build).as_ref().unwrap_or_else(|e| panic!("{e}"))
}

fn build() -> Result<Vec<u8>, String> {
    // One build at a time, also between test runs: they share the folders.
    let lock = File::create(std::env::temp_dir().join(format!("{PREFIX}build.lock"))).unwrap();
    lock.lock().unwrap();
    let target = temp().join(format!("{PREFIX}target"));
    // The same path each time, so cargo can reuse its output.
    let source = TempFolder(temp().join(format!("{PREFIX}src")));
    let _ = fs::remove_dir_all(&source.0);
    copy_sources(&source.0);

    let exe = target.join("debug/examples/overlay_probe.exe");
    let _ = fs::remove_file(&exe);
    let script = format!(
        "if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {{ $env:Path += ';' + $env:USERPROFILE + '\\.cargo\\bin' }}; \
         Set-Location -LiteralPath {}; $env:CARGO_TARGET_DIR = {}; \
         cargo rustc --locked -p eql-dps --example overlay_probe -- -C link-arg=/STACK:8388608; exit $LASTEXITCODE",
        // A debug build needs more than the 1 MB stack Windows gives by default.
        q(&win(&source.0)),
        q(&win(&target)),
    );
    let out = try_ps(&script, BUILD_LIMIT)?;
    if !out.ok {
        return Err(format!("the probe does not build on Windows:\n{}", out.text));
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

/// The probe, running in a folder of its own. Dropping it ends the probe and removes the folder.
struct Probe {
    folder: PathBuf,
    pid: u32,
}

impl Probe {
    fn start() -> Probe {
        let exe = probe();
        let mut probe = Probe { folder: temp().join(format!("{PREFIX}run-{}", unique())), pid: 0 };
        for dir in ["config", "Logs"] {
            fs::create_dir_all(probe.folder.join(dir)).unwrap();
        }
        fs::write(probe.folder.join("overlay_probe.exe"), exe).unwrap();
        fs::write(probe.folder.join("measure.ps1"), MEASURE).unwrap();
        fs::write(probe.folder.join("commands"), "").unwrap();
        let dir = win(&probe.folder);
        let pid = ps(&format!(
            // Its output is not redirected: PowerShell would then stay until the probe ends.
            "$p = Start-Process -PassThru -FilePath {} -WorkingDirectory {} \
             -ArgumentList 'config','Logs','commands'; $p.Id",
            q(&format!(r"{dir}\overlay_probe.exe")),
            q(&dir),
        ));
        probe.pid = pid.parse().unwrap_or_else(|_| panic!("not a pid: {pid}"));
        probe
    }

    fn look(&self) -> Option<Look> {
        Look::read(&ps(&format!("& {} -Id {}", q(&win(&self.folder.join("measure.ps1"))), self.pid)))
    }

    /// Measures until `want` holds. When it never does, returns the last look for the test to judge.
    fn look_until(&self, want: impl Fn(&Look) -> bool) -> Look {
        let end = Instant::now() + WINDOW_LIMIT;
        let mut last = None;
        while Instant::now() < end {
            last = self.look().or(last);
            if let Some(look) = last.as_ref().filter(|look| want(look)) {
                return look.clone();
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        last.unwrap_or_else(|| panic!("the probe shows no window; still running: {}", self.is_running()))
    }

    /// Chooses an item of the tray menu.
    fn pick(&self, id: &str) {
        let mut file = OpenOptions::new().append(true).open(self.folder.join("commands")).unwrap();
        file.write_all(format!("{id}\n").as_bytes()).unwrap();
    }

    fn is_running(&self) -> bool {
        !processes_in(&self.folder).is_empty()
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        // By folder, not only by pid: it holds nothing but this test's own exe.
        let stop = format!(
            "$d = {} + '\\'; Get-Process | Where-Object {{ $_.Path -and $_.Path.StartsWith($d, 'OrdinalIgnoreCase') }} \
             | Stop-Process -Force",
            q(&win(&self.folder))
        );
        let _ = try_ps(&stop, Duration::from_secs(30));
        // Windows keeps the exe locked for a moment after the process ends.
        for _ in 0..50 {
            if fs::remove_dir_all(&self.folder).is_ok() || !self.folder.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        eprintln!("left behind: {:?}", self.folder);
    }
}

#[track_caller]
fn assert_no_frame(look: &Look, when: &str) {
    assert_eq!(look.client, look.window, "{when}: the client area is the whole window: {look:?}");
    assert!(!look.dwm_draws_frame, "{when}: DWM draws no border or shadow: {look:?}");
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs WSL on Windows")]
fn the_window_has_no_frame_nh208_ac1() {
    let probe = Probe::start();
    assert_no_frame(&probe.look_until(Look::has_no_frame), "at start");
    // Changing the window's style must not bring the frame back.
    probe.pick("click-through");
    assert!(probe.look_until(|look| look.has(WS_EX_TRANSPARENT)).has(WS_EX_TRANSPARENT), "it is on");
    assert_no_frame(&probe.look_until(Look::has_no_frame), "while clicks pass through");
    probe.pick("click-through");
    assert!(!probe.look_until(|look| !look.has(WS_EX_TRANSPARENT)).has(WS_EX_TRANSPARENT), "it is off");
    assert_no_frame(&probe.look_until(Look::has_no_frame), "after turning it off");
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs WSL on Windows")]
fn clicks_pass_through_only_while_it_is_on_nh208_ac2() {
    let probe = Probe::start();
    let start = probe.look_until(|look| look.has(WS_EX_TOPMOST) && !look.has(WS_EX_TRANSPARENT));
    assert!(!start.has(WS_EX_TRANSPARENT), "off at start: {start:?}");
    assert!(start.has(WS_EX_TOPMOST), "on top at start: {start:?}");

    probe.pick("click-through");
    let on = probe.look_until(|look| look.has(WS_EX_TRANSPARENT));
    assert!(on.has(WS_EX_TRANSPARENT), "clicks pass through: {on:?}");
    assert!(on.has(WS_EX_TOPMOST), "on top while it is on: {on:?}");

    probe.pick("click-through");
    let off = probe.look_until(|look| !look.has(WS_EX_TRANSPARENT));
    assert!(!off.has(WS_EX_TRANSPARENT), "clicks land again: {off:?}");
    assert!(off.has(WS_EX_TOPMOST), "still on top: {off:?}");

    probe.pick("quit");
    let end = Instant::now() + WINDOW_LIMIT;
    while probe.is_running() {
        assert!(Instant::now() < end, "結束 ends the app");
        std::thread::sleep(Duration::from_millis(200));
    }
}
