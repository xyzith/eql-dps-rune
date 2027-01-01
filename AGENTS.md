# eql-dps-rune

EverQuest Legends 的傷害統計（Rune 視窗 + Rust 核心）。只出 Windows 版，Linux 只用來跑測試，不做 Web。

戰鬥怎麼算，以程式和 `crates/eql-core` 的測試為準。核心 crates 搬自 eql-dps（1276eb3），`crates/eql-core/tests/fox187_same_result_as_eql_dps.rs` 釘住它當時的結果。

`cargo run` 開視窗，`cargo test --workspace` 跑測試，在 Windows 上跑 `rebuild.ps1` 會重編、安裝並重開。

## 結構

一個 Cargo workspace：

- `crates/eql-log`：讀檔（`Tail`）、行首時間、找 log、`Hub` 和 `LogPlugin`。只讀一次檔，再把每一行分給各外掛。不放遊戲規則。
- `crates/eql-core`：戰鬥外掛 `Dps`，負責解析、算場次、產生畫面資料。資料流是 `Hub::poll` → `Dps::lines` → `Session::push_line` → `Meter::ui` → `snapshot::view`。開檔時的戰鬥掃描在 `scan.rs`。`Meter` 是 `Hub` 加上 `Dps`，其他外掛透過 `open_path_with` / `poll_with` 一起收行。畫面要多一個數字：在 `snapshot.rs` 算好，app 不重算。
- `plugins/eql-chat`：聊天外掛 `Chat`，負責公會和隊伍頻道的解析，以及雙向翻譯。翻譯靠這台電腦上的 llama-server（只准 `127.0.0.1` / `localhost`，比對完整的主機名稱）。設定沒寫 port 就在每次啟動時挑：先用 8765，被占用就換一個空的；沒寫 `gpu_layers` 就不帶 `-ngl`，由 llama-server 自己決定。頻道格式集中在 `parse.rs` 的 `OTHERS` / `MINE` 兩張表。整個專案只有這個 crate 會連網。
- `app`：Rune 視窗，套件和執行檔都叫 `eql-dps`，元件和顏色用 `rune-kit` 的深色主題。`src/lib.rs` 的 `app()` 組好 `rune::App`，`main.rs` 只負責指定視窗圖示和 `run()`；測試用 `app_with(Options)`，把設定目錄和 log 目錄指到暫存資料夾。
  - `reader.rs`：讀 log 的執行緒。畫面用 `try_meter()` 拿數字，拿不到就先留著舊的，不等它。
  - `chat.rs`：聊天欄的啟用條件、翻譯執行緒，以及開關 llama-server。`Chat` 的鎖只短暫拿著，模型在跑或在讀 log 時不拿；畫面用 `try_lock`，拿不到就先留著舊的。exe 旁沒有 `llama\llama-server.exe`、設定目錄也沒有 `chat-engine.txt` 時，沒有聊天欄，也不解析聊天。llama-server 連續 3 次起不來，或下載的模型 hash 不對（壞檔會刪掉），就停下來並在聊天欄說明，改了 `chat-engine.txt` 或重開 app 才再試。
  - `tray.rs`：系統匣圖示和「穿透」（滑鼠穿透到遊戲）的狀態，狀態列的按鈕、系統匣和視窗都跟著它。穿透開啟後視窗收不到點擊，只能從系統匣關掉；系統匣建不起來時不能打開。每次開 app 都是關的，不存檔。
  - `state.rs`：畫面的狀態和所有操作，每秒更新一次。選取規則在 `picks.rs`，欄寬在 `columns.rs`。
  - `view/`：只負責畫，一欄一個檔。`window()` 一開始用 `Cx::zoom` 設定整個畫面的大小，之後 view 和測試裡的座標、寬度都是縮放後的點（預設 120% 時，1320 寬的視窗是 1100）。視窗沒有標題列：`status.rs` 的狀態列空白處拖動視窗、右端是縮到最小、最大化（最大化時換成還原，跟著 `Cx::is_maximized`）和關閉，`mod.rs` 的 `resize_strips` 是四邊四角的縮放範圍，最大化時沒有。穿透開啟時狀態列不畫控制項，還留著的按鈕和輸入框不畫底色（`parts::bare`）。所有文字的黑邊由 `window()` 最後的 `parts::outline` 一次加上，各欄不用自己加；輸入框的提示字 Rune 不會描邊，所以用 `chat.rs` 的 `hint`，不用 `placeholder`。
  - `settings.rs`：設定檔。
  - 圖示：`assets/icon.png` 是原圖，1024×1024、透明底：劍旁的光暈是半透明，四個角完全透明。改了它就跑 `python3 app/assets/make-ico.py`（要 Pillow），把 `icon.ico` 一起 commit。`build.rs` 把 `icon.ico` 放進 Windows 的 exe（自己寫 `.res`，不需要資源編譯器），視窗、捷徑和安裝檔都用這一個；系統匣也是，`tray.rs` 的 `icon()` 把 `icon.ico` 裡每一張 bitmap（16 到 128 px）交給系統匣，Windows 依顯示縮放挑。
- `installer`：Windows 安裝檔的 NSIS 腳本和設定；同名的 Rust 套件沒有程式，只用來跑它的測試。

`crates/` 和 `plugins/` 不得依賴 Rune。

## 設定目錄只放哪些檔

`%APPDATA%\dev.eql.dps`（和 eql-dps 同一個），壞掉或不見就用預設值：

- `log-path.txt`：正在看的 log。
- `always-on-top.txt`：最上層，`1` 或 `0`。
- `clear-log.txt`：遊戲正在寫的 log 超過 50 MB 時要不要清空，`1` 才清；沒有這個檔就不清。
- `look.json`：只放外觀，也就是背景不透明度、整個畫面的大小（`zoom`，80 到 200，預設 120）、欄寬、欄位開關，以及個人欄展開了哪些傷害類別（`open_categories`，存類別名稱，例如 `近戰`；寵物的另外算，不分哪一隻都存成 `寵物 近戰`；預設全部收合）。
- `chat-engine.txt`：使用者自己寫的翻譯伺服器設定，app 只讀不寫。格式見 `plugins/eql-chat/src/engine.rs`。

內附的翻譯模型下載到 `%LOCALAPPDATA%\dev.eql.dps\models`，不放設定目錄。

## 不要做

- 不讀遊戲記憶體，不用 `ReadProcessMemory`。
- 場次和聊天都不寫進磁碟，不加資料庫。
- Rune 預設會把編好的 GPU pipeline 存到磁碟，`app()` 用 `.pipeline_cache(false)` 關掉，不要拿掉。
- 不把聊天送到這台電腦以外的地方，也不接雲端翻譯 API。唯一的對外連線是 `plugins/eql-chat/src/model.rs` 從 `https://huggingface.co/` 下載寫死的模型檔（網址釘在 commit，核對大小和 sha256），不要加別的。
- `fight.rs`、`parse.rs`、`scan.rs`，以及 eql-log 的 `time.rs`、`hub.rs`、`tail.rs`，不用 `SystemTime` 或 `Instant`，時間一律取行首。
- 一次只跟一個角色 log（`eqlog_<角色>_<伺服器>.txt`），不合併多個來源：`Hub` 只有一個 `Tail`，`is_you` 也只認一個角色。
- 不改 `eql_log::tail::SCAN_BYTES`（8MB）和 `CLEAR_BYTES`（50MB）。清空 log 預設關閉，只有使用者自己打開才清；打開後也只清檔名是角色 log、而且開檔後讀到新的一行的檔，備份和其他檔案不清。
- 不從召喚法術猜寵物是誰的：寵物對主人說話、回答 `/pet leader`、名字帶主人（`Mirel`s warder`），或自己施放的魅惑生效，才算主人的；其他名字各算各的。

- 視窗要同時是無邊框和透明，而且不要用 `App::titlebar`，也不要設 `undecorated_shadow`：這樣 Windows 才不會畫邊框、陰影和圓角。
- 結束 app 用 `tx.close_window()`，不用 `quit()`：`quit()` 不跑 `on_close`，llama-server 會留著。

## Rune 的版本

Rune 是 pre-release，用 git 依賴釘住 `dev` 的一個 rev（`app/Cargo.toml`）。`Cargo.lock` 要進 git。換版本時：

1. 改 `app/Cargo.toml` 的 `rev`。所有 Rune 套件（`rune`、`rune-kit`）用同一個網址和同一個 `rev`，不然 cargo 會編兩份 Rune。
2. `rust-toolchain.toml` 的 `channel` 改成那個 rev 的 `rust-toolchain.toml` 寫的版本。
3. 把那個 rev 的 `LICENSE` 和 `THIRD_PARTY_NOTICES.md` 複製到 `installer/licenses/`（檔名前面加 `Rune-`）。
4. 看 Rune 的 `CHANGELOG.md`，跑 `cargo test --workspace`，把 `Cargo.lock` 一起 commit。

查 API：Rune 原始碼在 `~/.cargo/git/checkouts/rune-*/<rev 前幾碼>/`，`docs/api-index.md` 列出 `App`、`El`、`Cx`、`Tx` 的方法，先查再寫。

## 檢查執行中的 app

debug 版可以開 inspect socket，用 `rune` CLI 看元素樹、截圖、點擊和按鍵：

```bash
# 裝 CLI，rev 和 app/Cargo.toml 一樣
cargo install --git https://github.com/anomalyco/rune --rev <rev> rune-cli
# 開視窗；沒有桌面的 Linux 加 --realtime，就不開視窗
cargo run -- --inspect-socket /tmp/eql-dps.sock
# 給 agent 用的 MCP（stdio）
rune inspect mcp --socket /tmp/eql-dps.sock
# 或直接下指令
rune inspect --socket /tmp/eql-dps.sock tree
```

Windows 的 socket 是 named pipe：`\\.\pipe\eql-dps`。只要看畫面長怎樣：`cargo run -- --snap out.png --settle`，不用開視窗。

## 安裝檔（Windows）

在 Windows 上跑根目錄的 `rebuild.ps1`：下載並核對 llama.cpp 和 NSIS、release 編譯、安裝、重開。編譯時靜態連結 C runtime，並把這台電腦的路徑從 exe 裡換掉。`-BuildOnly` 只編出 `target\installer\*-setup.exe`；`-Chat on|off|keep` 改聊天翻譯的選擇，預設沿用。

- `installer/bundle.json`：產品名稱、設定目錄的 id，以及兩個下載檔的網址和 sha256（換版本時一起改）。id 要和 `app/src/settings.rs` 的 `FOLDER` 一樣（有測試核對）。`rebuild.ps1` 和 `eql-dps.nsi` 不要寫死名稱和 id，測試靠它換成假的產品。
- `installer/eql-dps.nsi`：和舊的 Tauri 版用同一個名稱、資料夾和解除安裝登錄機碼，所以直接裝在它上面。上次有沒有選聊天翻譯，看安裝目錄有沒有 `llama\llama-server.exe`。安裝和更新都不刪設定與模型，只有解除安裝勾了「刪除 app 資料」（安靜模式用 `/DATA=1`）才刪。解除安裝先刪 exe 和 llama，重試約 10 秒仍刪不掉就中止（結束碼 2），留著 `uninstall.exe`、登錄機碼和 app 資料，可以再跑一次。
- 授權文字：根目錄的 `LICENSE`（本專案，MIT）和 `installer/licenses/` 的檔案都會裝到安裝目錄的 `licenses\`，解除安裝時一起刪。llama.cpp 的壓縮檔沒有它自己的 LICENSE，換版本時從那個 tag 複製成 `llama.cpp-LICENSE.txt`。
- 主程式不需要另外裝 Visual C++ runtime；llama.cpp 需要，缺 DLL 時聊天欄會說要裝哪個。
- 正在跑的 app 由安裝檔關掉，只關安裝目錄裡的，用 `cargo run` 開的不受影響。
- `eql-dps.exe` 被鎖住時，安裝檔重試約 10 秒，仍寫不進就中止（結束碼 2），舊的 exe 不變。中止的原因會寫到標準輸出（UTF-16），`rebuild.ps1` 靠它說明為什麼失敗，因為 `/S` 安裝時不顯示任何訊息。
- 含中文的 `rebuild.ps1` 要保留 UTF-8 BOM，不然 Windows PowerShell 會讀錯。

`installer/tests/` 從 WSL 叫 Windows 真的編、真的裝，用測試專用的產品名稱，結束後清掉，不碰已經裝好的 EQL DPS。叫不動 Windows 的地方會標成略過，並寫出要在哪裡跑什麼指令：沒有 `powershell.exe` 的機器（例如 Agent），以及沒有 WSL 通道（`/run/WSL`）的工單沙箱，每日測試也在沙箱裡。每次執行都重新判斷。通道在、但呼叫失敗或逾時，算失敗。

要真的跑，在 NAVI 的一般 WSL 終端機（沙箱外）、同一個 worktree 裡跑 `.fox/test-e2e installer/tests/<檔案>.rs`。新的測試照現有的寫 `#[cfg_attr(not(windows_reachable), ignore = "…")]`，原因裡的檔名換成自己的。

`fox208_overlay.rs` 也在這裡：它用 Windows 的 cargo 編 `app/examples/overlay_probe.rs`，從 PowerShell 量真的視窗（邊框、穿透樣式）。要量真視窗的測試照它寫。編譯快取留在 Windows 的 `%TEMP%\eql-dps-fox208-target`，可以刪，下次重編約四分鐘。

## 測試

在 Linux 上跑 `cargo test --workspace`，不需要顯示器（`installer` 的測試要在 WSL 上才會跑）。第一次要編 Rune，約兩分鐘。

app 的測試不開視窗，用 Rune 的 headless runtime：

```rust
let options = eql_dps::Options { config_dir, log_dir }; // 暫存資料夾
let mut rt = eql_dps::app_with(options).headless_runtime((960.0, 600.0), rune::Env::default());
rt.frame(0.0); // 畫第一個 frame
let tree = rt.accessibility_json(); // 根節點是視窗，名字就是標題；畫面上的東西在 children
```

元素有 `.key("…")` 就能用 `rt.find("…")` 找到位置、`rt.click("…")` 點它，動作之後再呼叫 `rt.frame(1.0 / 60.0)`。

Windows 專用的程式可以在 Linux 上做型別檢查：`rustup target add x86_64-pc-windows-msvc`，然後 `cargo check -p eql-dps --target x86_64-pc-windows-msvc`。

## Quick Brown Fox 工單

- `.fox/test-unit` 跑整個 workspace 的 `cargo test`，但排除 `eql-installer`，安裝檔測試只在 `test-e2e` 跑；`.fox/test-e2e` 只跑整合測試檔（`crates/*/tests/*.rs`、`plugins/*/tests/*.rs`、`app/tests/*.rs`、`installer/tests/*.rs`），其中 `installer/tests/` 一次只跑一個測試（`--test-threads=1`），因為它們都在同一個 Windows 上編譯、安裝和關 app。兩支都經過 `.fox/cargo-tap` 轉成 TAP。
- 工單的驗收標準寫在測試函式名稱裡，用 `fox<N>_ac<M>`（例如 `fn toggle_persists_fox42_ac1()`），`cargo-tap` 會把它轉成 `[FOX-42 AC1]`。
- 新的 e2e 測試一律開新檔 `fox<N>_<主題>.rs`，放在它測的那個 crate 的 `tests/`：畫面放 `app/tests/`，戰鬥放 `crates/eql-core/tests/`，讀檔放 `crates/eql-log/tests/`，聊天放 `plugins/eql-chat/tests/`，安裝檔和要量 Windows 真視窗的放 `installer/tests/`。不要加進已經有的測試檔。不需要畫面的測試不要放 `app/`，免得要先編 Rune。
- 驗收條件需要 Windows 時（`installer/tests/` 的測試），工單 session 在沙箱裡只會看到略過，略過不算通過。先做完其他所有事並 commit，交件前用 blocker 給 owner 要跑的完整指令（`cd <worktree> && .fox/test-e2e installer/tests/<檔案>.rs`），等 owner 在沙箱外跑完、貼回輸出。有失敗就由同一個 session 修，再請 owner 跑一次。
