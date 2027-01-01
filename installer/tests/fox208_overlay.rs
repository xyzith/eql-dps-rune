//! FOX-208: what Windows itself says about the app's window: no frame, and clicks passing through.
//! Builds app/examples/overlay_probe.rs with Windows' cargo and measures its window from PowerShell.
//!
//! Safety: runs only its own exe, from its own folder, with its own settings and logs. It ends only
//! what runs from that folder, and never touches the mouse or keyboard.

#[allow(dead_code)]
mod common;

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use common::{build_on_windows, processes_in, ps, q, win, RunFolder};

const PREFIX: &str = "eql-dps-fox208-";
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

/// The bytes of the probe, built on Windows.
fn probe() -> &'static [u8] {
    static PROBE: OnceLock<Result<Vec<u8>, String>> = OnceLock::new();
    // A failed build fails each test, without building again.
    PROBE
        .get_or_init(|| build_on_windows("--example overlay_probe", "", "examples/overlay_probe.exe"))
        .as_ref()
        .unwrap_or_else(|e| panic!("{e}"))
}

/// The probe, running in a folder of its own. Dropping it ends the probe and removes the folder.
struct Probe {
    folder: RunFolder,
    pid: u32,
}

impl Probe {
    fn start() -> Probe {
        let exe = probe();
        let mut probe = Probe { folder: RunFolder::new(&format!("{PREFIX}run-")), pid: 0 };
        for dir in ["config", "Logs"] {
            fs::create_dir_all(probe.folder.0.join(dir)).unwrap();
        }
        fs::write(probe.folder.0.join("overlay_probe.exe"), exe).unwrap();
        fs::write(probe.folder.0.join("measure.ps1"), MEASURE).unwrap();
        fs::write(probe.folder.0.join("commands"), "").unwrap();
        let dir = win(&probe.folder.0);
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
        Look::read(&ps(&format!("& {} -Id {}", q(&win(&self.folder.0.join("measure.ps1"))), self.pid)))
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
        let mut file = OpenOptions::new().append(true).open(self.folder.0.join("commands")).unwrap();
        file.write_all(format!("{id}\n").as_bytes()).unwrap();
    }

    fn is_running(&self) -> bool {
        !processes_in(&self.folder.0).is_empty()
    }
}

#[track_caller]
fn assert_no_frame(look: &Look, when: &str) {
    assert_eq!(look.client, look.window, "{when}: the client area is the whole window: {look:?}");
    assert!(!look.dwm_draws_frame, "{when}: DWM draws no border or shadow: {look:?}");
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox208_overlay.rs in a normal WSL terminal, outside the sandbox")]
fn the_window_has_no_frame_fox208_ac1() {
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
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox208_overlay.rs in a normal WSL terminal, outside the sandbox")]
fn clicks_pass_through_only_while_it_is_on_fox208_ac2() {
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
