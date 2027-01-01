//! FOX-220: the app icon without its black square, as Windows sees it: in the exe, on the running
//! window, and in the installer and its uninstaller. Every icon is drawn by Windows on black and on
//! white and compared with app/assets/icon.png drawn the same way, and its corners must show only
//! the background. Built like fox202_app_icon.rs.
//!
//! Safety: the app runs from its own folder with `%APPDATA%` and `%LOCALAPPDATA%` pointed there, so
//! it never sees the owner's settings. The installer runs under a `Lab`'s test identity.

#[allow(dead_code)]
mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use common::{build_on_windows, processes_in, ps, q, win, Lab, RunFolder};

const PREFIX: &str = "eql-dps-fox220-";
const WINDOW_LIMIT: Duration = Duration::from_secs(20);
const SIZES: [u32; 4] = [16, 32, 48, 256];
/// Mean difference per colour channel (0 to 255) from icon.png scaled to the same size, the worse
/// of black and white behind both. The same bound as FOX-202: a fair resize stays well under it; the
/// old picture with its black square is far above on white, a blank icon far above on black.
const MAX_DIFF: f64 = 10.0;

/// Compares icons with `$Picture`: each image of the icon Explorer shows for `$Exe`, as
/// `<size>=<difference>,<corners>` lines, or the window icons of process `$Id`, as
/// `big=<size>,<difference>,<corners>` or `big=none`. `<corners>` is four numbers `a/b/c/d`, how far
/// each corner is from the background it is drawn on: 0 when it is fully transparent. Prints nothing
/// for an exe without an icon or a process without a window.
const COMPARE: &str = r#"param([string]$Picture, [string]$Exe, [uint32]$Id)
$ErrorActionPreference = 'Stop'
Add-Type -ReferencedAssemblies System.Drawing @'
using System; using System.Collections.Generic; using System.Drawing; using System.Drawing.Drawing2D;
using System.Drawing.Imaging; using System.Globalization; using System.Runtime.InteropServices;
public struct Box { public int L, T, R, B; }
public struct IconInfo { public int IsIcon, X, Y; public IntPtr Mask, Color; }
public struct Bits { public int Type, Width, Height, WidthBytes; public ushort Planes, Depth; public IntPtr Data; }
public static class Icons {
  delegate bool EachName(IntPtr m, IntPtr type, IntPtr name, IntPtr l);
  delegate bool EachWindow(IntPtr h, IntPtr l);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr LoadLibraryExW(string f, IntPtr z, uint flags);
  [DllImport("kernel32.dll")] static extern bool EnumResourceNamesW(IntPtr m, IntPtr type, EachName e, IntPtr l);
  [DllImport("kernel32.dll")] static extern IntPtr FindResourceW(IntPtr m, IntPtr name, IntPtr type);
  [DllImport("kernel32.dll")] static extern IntPtr LoadResource(IntPtr m, IntPtr r);
  [DllImport("kernel32.dll")] static extern IntPtr LockResource(IntPtr r);
  [DllImport("kernel32.dll")] static extern int SizeofResource(IntPtr m, IntPtr r);
  [DllImport("user32.dll")] static extern IntPtr CreateIconFromResourceEx(byte[] b, int n, bool icon, int ver, int w, int h, uint flags);
  [DllImport("user32.dll")] static extern bool DrawIconEx(IntPtr dc, int x, int y, IntPtr icon, int w, int h, int step, IntPtr brush, int flags);
  [DllImport("user32.dll")] static extern bool GetIconInfo(IntPtr icon, out IconInfo i);
  [DllImport("gdi32.dll")] static extern int GetObjectW(IntPtr o, int n, out Bits b);
  [DllImport("user32.dll")] static extern bool EnumWindows(EachWindow e, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out Box r);
  [DllImport("user32.dll")] static extern IntPtr SendMessageTimeoutW(IntPtr h, uint m, IntPtr w, IntPtr l, uint flags, uint ms, out IntPtr result);
  [DllImport("user32.dll")] static extern IntPtr GetClassLongPtrW(IntPtr h, int i);
  [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
  [DllImport("gdi32.dll")] static extern IntPtr CreateDIBSection(IntPtr dc, byte[] info, uint usage, out IntPtr bits, IntPtr section, uint offset);
  [DllImport("gdi32.dll")] static extern IntPtr SelectObject(IntPtr dc, IntPtr o);
  [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr o);
  [DllImport("gdi32.dll")] static extern bool DeleteDC(IntPtr dc);
  [DllImport("gdi32.dll")] static extern bool GdiFlush();

  static byte[] Resource(IntPtr m, IntPtr name, int type) {
    IntPtr r = FindResourceW(m, name, (IntPtr)type);
    if (r == IntPtr.Zero) throw new Exception("no resource of type " + type);
    byte[] bytes = new byte[SizeofResource(m, r)];
    Marshal.Copy(LockResource(LoadResource(m, r)), bytes, 0, bytes.Length);
    return bytes;
  }
  // The real width, not what the icon's directory says: PNG has it big-endian at 16, a bitmap at 4.
  static int Width(byte[] b) {
    return b[0] == 0x89 ? b[16] << 24 | b[17] << 16 | b[18] << 8 | b[19] : BitConverter.ToInt32(b, 4);
  }
  // The icon as Windows draws it on `background`, into a plain top-down 32-bit DIB, as BGRA. Not
  // into a GDI+ Graphics' HDC: half-transparent pixels did not come out blended there.
  static byte[] Drawn(IntPtr icon, int size, Color background) {
    byte[] info = new byte[40];
    BitConverter.GetBytes(40).CopyTo(info, 0);
    BitConverter.GetBytes(size).CopyTo(info, 4);
    BitConverter.GetBytes(-size).CopyTo(info, 8);
    BitConverter.GetBytes((short)1).CopyTo(info, 12);
    BitConverter.GetBytes((short)32).CopyTo(info, 14);
    IntPtr bits;
    IntPtr map = CreateDIBSection(IntPtr.Zero, info, 0, out bits, IntPtr.Zero, 0);
    if (map == IntPtr.Zero) throw new Exception("CreateDIBSection failed");
    IntPtr dc = CreateCompatibleDC(IntPtr.Zero);
    IntPtr old = SelectObject(dc, map);
    try {
      byte[] bytes = new byte[size * size * 4];
      for (int i = 0; i < bytes.Length; i += 4) {
        bytes[i] = background.B; bytes[i + 1] = background.G; bytes[i + 2] = background.R; bytes[i + 3] = 255;
      }
      Marshal.Copy(bytes, 0, bits, bytes.Length);
      if (!DrawIconEx(dc, 0, 0, icon, size, size, 0, IntPtr.Zero, 3)) throw new Exception("DrawIconEx failed");
      GdiFlush();
      Marshal.Copy(bits, bytes, 0, bytes.Length);
      return bytes;
    } finally {
      SelectObject(dc, old);
      DeleteDC(dc);
      DeleteObject(map);
    }
  }
  static byte[] Pixels(int size, Color background, Action<Graphics> draw) {
    using (Bitmap map = new Bitmap(size, size, PixelFormat.Format32bppRgb)) {
      using (Graphics g = Graphics.FromImage(map)) { g.Clear(background); draw(g); }
      BitmapData d = map.LockBits(new Rectangle(0, 0, size, size), ImageLockMode.ReadOnly, map.PixelFormat);
      byte[] bytes = new byte[size * size * 4];
      Marshal.Copy(d.Scan0, bytes, 0, bytes.Length);
      map.UnlockBits(d);
      return bytes;
    }
  }
  // `<difference>,<corners>`: the mean difference per colour channel from the picture, both drawn on
  // black and on white (the worse counts), and for each corner how far the icon drawn there is from
  // the background (0 is fully transparent), top-left, top-right, bottom-left, bottom-right.
  static string Measure(IntPtr icon, int size, Image picture) {
    double worst = 0;
    int[] corners = new int[4];
    int[] at = { 0, size - 1, size * (size - 1), size * size - 1 };
    foreach (Color background in new Color[] { Color.Black, Color.White }) {
      byte[] a = Drawn(icon, size, background);
      byte[] b = Pixels(size, background, g => {
        g.InterpolationMode = InterpolationMode.HighQualityBicubic;
        g.PixelOffsetMode = PixelOffsetMode.HighQuality;
        using (ImageAttributes edge = new ImageAttributes()) {
          edge.SetWrapMode(WrapMode.TileFlipXY);
          g.DrawImage(picture, new Rectangle(0, 0, size, size), 0, 0, picture.Width, picture.Height, GraphicsUnit.Pixel, edge);
        }
      });
      long sum = 0;
      for (int i = 0; i < a.Length; i++) if (i % 4 != 3) sum += Math.Abs(a[i] - b[i]);
      worst = Math.Max(worst, sum / (size * size * 3.0));
      for (int k = 0; k < 4; k++)
        for (int c = 0; c < 3; c++) corners[k] = Math.Max(corners[k], Math.Abs(a[at[k] * 4 + c] - background.R));
    }
    return worst.ToString("F1", CultureInfo.InvariantCulture) + "," + string.Join("/", corners);
  }
  public static List<string> OfExe(string exe, Image picture) {
    List<string> lines = new List<string>();
    IntPtr m = LoadLibraryExW(exe, IntPtr.Zero, 0x22); // as data: nothing in it runs
    if (m == IntPtr.Zero) throw new Exception("cannot open " + exe + ": " + Marshal.GetLastWin32Error());
    Exception failed = null;
    EnumResourceNamesW(m, (IntPtr)14, (mm, type, name, l) => {
      try {
        byte[] group = Resource(m, name, 14);
        for (int i = 0; i < BitConverter.ToUInt16(group, 4); i++) {
          byte[] image = Resource(m, (IntPtr)BitConverter.ToUInt16(group, 6 + 14 * i + 12), 3);
          int size = Width(image);
          IntPtr icon = CreateIconFromResourceEx(image, image.Length, true, 0x30000, size, size, 0);
          if (icon == IntPtr.Zero) throw new Exception("not an icon image: " + size + " px");
          lines.Add(size + "=" + Measure(icon, size, picture));
        }
      } catch (Exception e) { failed = e; }
      return false; // Explorer shows the first group
    }, IntPtr.Zero);
    if (failed != null) throw failed;
    return lines;
  }
  static IntPtr Ask(IntPtr h, int which) {
    IntPtr icon;
    SendMessageTimeoutW(h, 0x7F, (IntPtr)which, IntPtr.Zero, 2, 2000, out icon); // WM_GETICON
    return icon;
  }
  static string Look(string name, IntPtr icon, Image picture) {
    IconInfo info; Bits bits;
    if (icon == IntPtr.Zero || !GetIconInfo(icon, out info)) return name + "=none";
    if (GetObjectW(info.Color, Marshal.SizeOf(typeof(Bits)), out bits) == 0) return name + "=none";
    return name + "=" + bits.Width + "," + Measure(icon, bits.Width, picture);
  }
  public static List<string> OfWindow(uint pid, Image picture) {
    IntPtr h = IntPtr.Zero;
    EnumWindows((w, l) => {
      uint owner; GetWindowThreadProcessId(w, out owner);
      Box c; GetClientRect(w, out c);
      if (owner != pid || !IsWindowVisible(w) || c.R <= 300) return true;
      h = w; return false;
    }, IntPtr.Zero);
    List<string> lines = new List<string>();
    if (h == IntPtr.Zero) return lines;
    // The window's own icon first, then its class's, as the taskbar and Alt+Tab do.
    IntPtr big = Ask(h, 1), small = Ask(h, 0);
    if (small == IntPtr.Zero) small = Ask(h, 2);
    if (big == IntPtr.Zero) big = GetClassLongPtrW(h, -14);
    if (small == IntPtr.Zero) small = GetClassLongPtrW(h, -34);
    lines.Add(Look("big", big, picture));
    lines.Add(Look("small", small, picture));
    return lines;
  }
}
'@
$image = [Drawing.Image]::FromFile($Picture)
if ($Exe) { [Icons]::OfExe($Exe, $image) } else { [Icons]::OfWindow($Id, $image) }
"#;

/// How one icon image looks next to icon.png.
#[derive(Debug, Clone, Copy)]
struct Look {
    diff: f64,
    /// Top-left, top-right, bottom-left, bottom-right: 0 is fully transparent.
    corners: [u32; 4],
}

impl Look {
    /// `<difference>,<a>/<b>/<c>/<d>`.
    fn parse(text: &str) -> Look {
        let (diff, corners) = text.split_once(',').unwrap_or_else(|| panic!("not difference,corners: {text}"));
        let corners: Vec<u32> = corners.split('/').map(|c| c.parse().unwrap()).collect();
        Look { diff: diff.parse().unwrap(), corners: corners.try_into().unwrap_or_else(|_| panic!("not 4 corners: {text}")) }
    }

    fn is_app_icon(&self) -> bool {
        self.diff <= MAX_DIFF
    }

    fn corners_clear(&self) -> bool {
        self.corners == [0; 4]
    }
}

/// A test's own folder on Windows, with what `compare` needs.
struct Folder(RunFolder);

impl Folder {
    fn new() -> Folder {
        let folder = Folder(RunFolder::new(PREFIX));
        fs::write(folder.path().join("compare.ps1"), COMPARE).unwrap();
        let picture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../app/assets/icon.png");
        fs::copy(picture, folder.path().join("icon.png")).unwrap();
        folder
    }

    fn path(&self) -> &Path {
        &self.0.0
    }

    fn compare(&self, args: &str) -> String {
        let (script, picture) = (self.path().join("compare.ps1"), self.path().join("icon.png"));
        ps(&format!("& {} -Picture {} {args}", q(&win(&script)), q(&win(&picture))))
    }

    /// Each image in the exe's icon by its size in px.
    fn icon_of(&self, exe: &Path) -> BTreeMap<u32, Look> {
        let text = self.compare(&format!("-Exe {}", q(&win(exe))));
        let lines = text.lines().map(|line| line.split_once('=').unwrap_or_else(|| panic!("not size=look: {text}")));
        lines.map(|(size, look)| (size.parse().unwrap(), Look::parse(look))).collect()
    }
}

/// The bytes of eql-dps.exe, built on Windows.
fn app() -> &'static [u8] {
    static APP: OnceLock<Result<Vec<u8>, String>> = OnceLock::new();
    // Without the console window a debug build has: it would be a second window of the process.
    let no_console = "-C link-arg=/SUBSYSTEM:WINDOWS -C link-arg=/ENTRY:mainCRTStartup";
    // A failed build fails each test, without building again.
    APP.get_or_init(|| build_on_windows("--bin eql-dps", no_console, "eql-dps.exe"))
        .as_ref()
        .unwrap_or_else(|e| panic!("{e}"))
}

#[track_caller]
fn assert_transparent_app_icon(what: &str, icon: &BTreeMap<u32, Look>) {
    assert!(!icon.is_empty(), "{what} has no icon in it: Windows shows its default one");
    let wrong: Vec<_> = icon.iter().filter(|(_, look)| !look.is_app_icon()).collect();
    assert!(
        wrong.is_empty(),
        "{what}: these images are not the transparent app/assets/icon.png (px, look; {MAX_DIFF} is allowed): {wrong:?}"
    );
    let corners: Vec<_> = icon.iter().filter(|(_, look)| !look.corners_clear()).collect();
    assert!(corners.is_empty(), "{what}: these images have corners that are not fully transparent: {corners:?}");
    let missing: Vec<_> = SIZES.iter().filter(|size| !icon.contains_key(size)).collect();
    assert!(missing.is_empty(), "{what}: its icon has no {missing:?} px image, only {:?}", icon.keys());
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox220_transparent_icon.rs in a normal WSL terminal, outside the sandbox")]
fn exe_has_the_transparent_app_icon_in_all_sizes_fox220_ac4() {
    let folder = Folder::new();
    let exe = folder.path().join("eql-dps.exe");
    fs::write(&exe, app()).unwrap();

    assert_transparent_app_icon("eql-dps.exe", &folder.icon_of(&exe));
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox220_transparent_icon.rs in a normal WSL terminal, outside the sandbox")]
fn running_window_shows_the_transparent_app_icon_big_and_small_fox220_ac5() {
    let folder = Folder::new();
    let exe = folder.path().join("eql-dps.exe");
    fs::write(&exe, app()).unwrap();
    // An empty log of its own, so the app does not look for the owner's.
    let log = folder.path().join("eqlog_Rowan_freeport.txt");
    let settings = folder.path().join("Roaming/dev.eql.dps");
    fs::create_dir_all(&settings).unwrap();
    fs::write(&log, "").unwrap();
    fs::write(settings.join("log-path.txt"), win(&log)).unwrap();
    let pid = ps(&format!(
        "$env:APPDATA = {}; $env:LOCALAPPDATA = {}; (Start-Process -PassThru -FilePath {} -WorkingDirectory {}).Id",
        q(&win(&folder.path().join("Roaming"))),
        q(&win(&folder.path().join("Local"))),
        q(&win(&exe)),
        q(&win(folder.path())),
    ));

    // `big=<size>,<difference>,<corners>` or `big=none`.
    let look = |line: &str| line.split_once('=').and_then(|(_, rest)| rest.split_once(',')).map(|(_, look)| Look::parse(look));
    let is_good = |line: &str| look(line).is_some_and(|look| look.is_app_icon() && look.corners_clear());
    // The icon may come a moment after the window.
    let end = Instant::now() + WINDOW_LIMIT;
    let mut last = String::new();
    while Instant::now() < end && !(last.lines().count() == 2 && last.lines().all(is_good)) {
        std::thread::sleep(Duration::from_millis(200));
        let now = folder.compare(&format!("-Id {pid}"));
        last = if now.is_empty() { last } else { now };
    }

    assert!(!last.is_empty(), "the app shows no window; still running: {}", !processes_in(folder.path()).is_empty());
    let names: Vec<_> = last.lines().filter_map(|line| line.split_once('=').map(|(name, _)| name)).collect();
    assert_eq!(names, ["big", "small"], "the window's icons: {last}");
    let wrong: Vec<_> = last.lines().filter(|line| !look(line).is_some_and(|look| look.is_app_icon())).collect();
    assert!(
        wrong.is_empty(),
        "the window's icon is not the transparent app/assets/icon.png \
         (`none`, or its px, difference and corners; {MAX_DIFF} is allowed): {wrong:?}"
    );
    let corners: Vec<_> = last.lines().filter(|line| !look(line).is_some_and(|look| look.corners_clear())).collect();
    assert!(corners.is_empty(), "the window's icon has corners that are not fully transparent: {corners:?}");
}

#[test]
#[cfg_attr(not(windows_reachable), ignore = "needs Windows through WSL: run .fox/test-e2e installer/tests/fox220_transparent_icon.rs in a normal WSL terminal, outside the sandbox")]
fn installer_and_uninstaller_have_the_transparent_app_icon_fox220_ac6() {
    let folder = Folder::new();
    // The real app: the installer may take the icon from it.
    let lab = Lab::with_app(app());
    lab.rebuild_ok("-BuildOnly");
    let setups = lab.setups();
    assert_eq!(setups.len(), 1, "one installer: {setups:?}");
    let setup = folder.icon_of(&setups[0]);
    // The uninstaller exists only once the installer has written it.
    lab.setup("/CHAT=0");
    let uninstaller = folder.icon_of(&lab.install_dir().join("uninstall.exe"));

    assert_transparent_app_icon("the installer", &setup);
    assert_transparent_app_icon("the uninstaller", &uninstaller);
}
