$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $Root

# Stop running SnipVR.IQ / background adb.exe daemon so binaries never hit file-lock errors
Stop-Process -Name "snipvr-iq","SnipVR.IQ","adb" -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 400

# Shared global cache so fresh zip extracts reuse compiled Rust crates + FFmpeg + ADB (rebuilds in ~5-15s!)
$SharedCache = Join-Path $env:LOCALAPPDATA "SnipVR_BuildCache"
$SharedTarget = Join-Path $SharedCache "target"
$SharedBins = Join-Path $SharedCache "binaries"
New-Item -ItemType Directory -Force -Path $SharedTarget | Out-Null
New-Item -ItemType Directory -Force -Path $SharedBins | Out-Null

$env:CARGO_TARGET_DIR = $SharedTarget
$BinDir = Join-Path $Root "src-tauri\binaries"
New-Item -ItemType Directory -Force -Path $BinDir | Out-Null

Write-Host "Using shared build cache: $SharedCache" -ForegroundColor DarkCyan

Write-Host "=== 1. Checking Visual Studio C++ Build Tools (MSVC linker) ===" -ForegroundColor Cyan
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$hasMsvc = $false
if (Test-Path $vswhere) {
    $vcPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>$null
    if ($vcPath) { $hasMsvc = $true }
}

if (-not $hasMsvc) {
    Write-Host "Visual Studio C++ Build Tools (link.exe) not found! Installing via winget (one-time)..." -ForegroundColor Yellow
    if (Get-Command winget -ErrorAction SilentlyContinue) {
        & winget install -e --id Microsoft.VisualStudio.2022.BuildTools `
            --accept-package-agreements --accept-source-agreements `
            --override "--quiet --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
        if ($LASTEXITCODE -ne 0) {
            throw "VS Build Tools install failed. Please install 'Desktop development with C++' from https://visualstudio.microsoft.com/visual-cpp-build-tools/ and re-run."
        }
    } else {
        throw "Please install Visual Studio Build Tools ('Desktop development with C++') from https://visualstudio.microsoft.com/visual-cpp-build-tools/ and re-run."
    }
}
Write-Host "MSVC C++ Build Tools OK." -ForegroundColor Green

Write-Host "=== 2. Checking Rust Toolchain (cargo) ===" -ForegroundColor Cyan
$env:Path = "$env:USERPROFILE\.cargo\bin;" + $env:Path
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "Rust not found. Installing rustup via winget..." -ForegroundColor Yellow
    & winget install -e --id Rustlang.Rustup --accept-package-agreements --accept-source-agreements
    $env:Path = "$env:USERPROFILE\.cargo\bin;" + $env:Path
}
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "Cargo is not available yet. Close and reopen this script after Rustup finishes installing."
}

Write-Host "=== 3. Checking Tauri CLI v2 ===" -ForegroundColor Cyan
$hasTauri = $false
try {
    & cargo tauri --version 2>$null | Out-Null
    if ($LASTEXITCODE -eq 0) { $hasTauri = $true }
} catch {}
if (-not $hasTauri) {
    Write-Host "Installing cargo tauri-cli v2 (one-time setup)..." -ForegroundColor Yellow
    & cargo install tauri-cli --version "^2" --locked
    if ($LASTEXITCODE -ne 0) {
        throw "Failed to install tauri-cli."
    }
}

Write-Host "=== 4. Syncing Cached FFmpeg & Google ADB ===" -ForegroundColor Cyan
$CachedFfmpeg = Join-Path $SharedBins "ffmpeg.exe"
if (-not (Test-Path $CachedFfmpeg)) {
    Write-Host "Downloading FFmpeg (one-time cache)..." -ForegroundColor Yellow
    $FfZip = Join-Path $SharedCache "ffmpeg_dl.zip"
    $FfTmp = Join-Path $SharedCache "ffmpeg_tmp"
    Invoke-WebRequest -Uri "https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip" -OutFile $FfZip
    Expand-Archive -Path $FfZip -DestinationPath $FfTmp -Force
    $ffFound = Get-ChildItem $FfTmp -Recurse -Filter "ffmpeg.exe" | Select-Object -First 1
    if ($ffFound) { Copy-Item $ffFound.FullName -Destination $CachedFfmpeg -Force }
    Remove-Item $FfZip -Force -ErrorAction SilentlyContinue
    Remove-Item $FfTmp -Recurse -Force -ErrorAction SilentlyContinue
}
Copy-Item $CachedFfmpeg -Destination (Join-Path $BinDir "ffmpeg.exe") -Force

$CachedAdb = Join-Path $SharedBins "adb.exe"
if (-not (Test-Path $CachedAdb)) {
    Write-Host "Downloading Google ADB Platform-Tools (one-time cache)..." -ForegroundColor Yellow
    $AdbZip = Join-Path $SharedCache "platform-tools.zip"
    $AdbTmp = Join-Path $SharedCache "platform_tools_tmp"
    Invoke-WebRequest -Uri "https://dl.google.com/android/repository/platform-tools-latest-windows.zip" -OutFile $AdbZip
    Expand-Archive -Path $AdbZip -DestinationPath $AdbTmp -Force
    foreach ($f in @("adb.exe", "AdbWinApi.dll", "AdbWinUsbApi.dll")) {
        $src = Join-Path $AdbTmp "platform-tools\$f"
        if (Test-Path $src) { Copy-Item $src -Destination (Join-Path $SharedBins $f) -Force }
    }
    Remove-Item $AdbZip -Force -ErrorAction SilentlyContinue
    Remove-Item $AdbTmp -Recurse -Force -ErrorAction SilentlyContinue
}
foreach ($f in @("adb.exe", "AdbWinApi.dll", "AdbWinUsbApi.dll")) {
    $src = Join-Path $SharedBins $f
    if (Test-Path $src) { Copy-Item $src -Destination (Join-Path $BinDir $f) -Force }
}

Write-Host "=== 5. Building SnipVR.IQ (Fast Incremental Build) ===" -ForegroundColor Cyan
Push-Location (Join-Path $Root "src-tauri")
try {
    & cargo clean -p snipvr-iq
    & cargo tauri build --bundles nsis
    if ($LASTEXITCODE -ne 0) {
        throw "cargo tauri build failed (exit code $LASTEXITCODE)."
    }
} finally {
    Pop-Location
}

# Copy final outputs into local dist\ folder for easy access
$DistOut = Join-Path $Root "dist"
New-Item -ItemType Directory -Force -Path $DistOut | Out-Null
$ExeBuilt = Join-Path $SharedTarget "release\snipvr-iq.exe"
$NsisDir = Join-Path $SharedTarget "release\bundle\nsis"
if (Test-Path $ExeBuilt) { Copy-Item $ExeBuilt -Destination (Join-Path $DistOut "SnipVR.IQ.exe") -Force }
if (Test-Path $NsisDir) {
    Get-ChildItem $NsisDir -Filter "*.exe" | ForEach-Object {
        Copy-Item $_.FullName -Destination (Join-Path $DistOut $_.Name) -Force
    }
}

Write-Host ""
Write-Host "Build complete! Outputs copied to: $DistOut" -ForegroundColor Green
Get-ChildItem $DistOut | ForEach-Object { Write-Host "  -> $($_.Name)" -ForegroundColor Cyan }
