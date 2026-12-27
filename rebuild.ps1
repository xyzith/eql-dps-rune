# Builds the EQL DPS installer on Windows, installs it over the current version and opens the app.
#   powershell -NoProfile -ExecutionPolicy Bypass -File <repo>\rebuild.ps1
#
# -BuildOnly   only build the installer: the running app and the install are left alone.
# -Chat        keep (default) leaves the chat translation as it is installed now; on / off changes it.
#
# Keep this file UTF-8 with a BOM: Windows PowerShell reads it as the system code page without one.

param(
    [ValidateSet("keep", "on", "off")]
    [string]$Chat = "keep",
    [switch]$BuildOnly
)

$ErrorActionPreference = "Stop"
# The progress bar makes Invoke-WebRequest many times slower.
$ProgressPreference = "SilentlyContinue"
Add-Type -AssemblyName System.IO.Compression.FileSystem

$Root = $PSScriptRoot
$Installer = Join-Path $Root "installer"
$Out = Join-Path $Root "target\installer"
# Product name and pinned downloads. To move llama.cpp, change its url and sha256 together
# (the GitHub release page shows the digest).
$Bundle = Get-Content (Join-Path $Installer "bundle.json") -Raw -Encoding UTF8 | ConvertFrom-Json

# Unpacks a pinned download into $To. Nothing is unpacked unless the hash matches.
function Expand-Pinned($Pin, [string]$To) {
    $file = $Pin.url.Split("/")[-1]
    $cache = Join-Path $Root ".cache"
    $zip = Join-Path $cache $file
    New-Item -ItemType Directory -Force -Path $cache | Out-Null
    if (-not (Test-Path $zip) -or (Get-FileHash -Algorithm SHA256 $zip).Hash -ne $Pin.sha256) {
        Write-Host "下載 $file"
        Invoke-WebRequest -Uri $Pin.url -OutFile $zip -UseBasicParsing
        $hash = (Get-FileHash -Algorithm SHA256 $zip).Hash.ToLower()
        if ($hash -ne $Pin.sha256) {
            Remove-Item $zip -Force
            throw "$file 的 sha256 不對：應該是 $($Pin.sha256)，下載到的是 $hash"
        }
    }
    [System.IO.Compression.ZipFile]::ExtractToDirectory($zip, $To)
}

function Build-Installer {
    # Start empty, so a failed build leaves no older installer behind to be taken for this one.
    if (Test-Path $Out) { Remove-Item $Out -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $Out | Out-Null

    $llama = Join-Path $Out "llama"
    Expand-Pinned $Bundle.llama $llama
    if (-not (Test-Path (Join-Path $llama "llama-server.exe"))) {
        throw "llama.cpp 的壓縮檔裡沒有 llama-server.exe"
    }
    $nsis = Join-Path $Out "nsis"
    Expand-Pinned $Bundle.nsis $nsis
    $makensis = (Get-ChildItem $nsis -Filter makensis.exe -Recurse -Depth 1 | Select-Object -First 1).FullName

    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        $env:Path += ";$env:USERPROFILE\.cargo\bin"
    }
    Write-Host "重編"
    $target = Join-Path $Root "target"
    # crt-static: the app then runs without the Visual C++ runtime installed.
    # The remaps keep this machine's folders, and so the Windows user name, out of the exe.
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }
    $flags = @("-Ctarget-feature=+crt-static", "--remap-path-prefix=$cargoHome=cargo", "--remap-path-prefix=$Root=src")
    $before = $env:CARGO_ENCODED_RUSTFLAGS
    Push-Location $Root
    try {
        # Split at 0x1F, so a folder with a space in it stays in one piece.
        $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1F
        & cargo build --release --locked --target-dir $target -p eql-dps
    }
    finally {
        $env:CARGO_ENCODED_RUSTFLAGS = $before
        Pop-Location
    }
    if ($LASTEXITCODE -ne 0) { throw "cargo build 失敗，結束碼 $LASTEXITCODE" }

    $version = [regex]::Match((Get-Content (Join-Path $Root "app\Cargo.toml") -Raw), '(?m)^version\s*=\s*"([\d.]+)"').Groups[1].Value
    $setup = Join-Path $Out "$($Bundle.name)_${version}_x64-setup.exe"
    & $makensis /V2 /INPUTCHARSET UTF8 `
        "/DNAME=$($Bundle.name)" "/DBUNDLE_ID=$($Bundle.id)" "/DVERSION=$version" `
        "/DEXE=$(Join-Path $target 'release\eql-dps.exe')" "/DLLAMA_DIR=$llama" "/DOUTFILE=$setup" `
        (Join-Path $Installer "eql-dps.nsi") | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "makensis 失敗，結束碼 $LASTEXITCODE" }
    return $setup
}

$setup = Build-Installer
Write-Host "安裝檔：$setup"
if ($BuildOnly) { exit 0 }

Write-Host "安裝（聊天翻譯：$Chat）"
# The installer closes the running app itself.
$setupArgs = @("/S") + $(switch ($Chat) { "on" { "/CHAT=1" } "off" { "/CHAT=0" } })
# Where the installer writes why it stopped; it shows nothing itself when it runs silently.
$reason = Join-Path $Out "setup-error.txt"
$install = Start-Process -FilePath $setup -ArgumentList $setupArgs -RedirectStandardOutput $reason -PassThru
$null = $install.Handle # without this ExitCode stays empty
if (-not $install.WaitForExit(180000)) { throw "安裝超過 3 分鐘" }
if ($install.ExitCode -ne 0) {
    throw "安裝失敗，結束碼 $($install.ExitCode)：$(Get-Content -LiteralPath $reason -Raw -Encoding Unicode)"
}

$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\$($Bundle.name)"
$app = Join-Path (Get-ItemProperty $key).InstallLocation "eql-dps.exe"
Write-Host "開啟 $app"
Start-Process -FilePath $app
exit 0
