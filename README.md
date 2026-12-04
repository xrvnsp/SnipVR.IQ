<p align="center">
  <img src="docs/app_icon.png" alt="SnipVR.IQ Neo-Brutalist Icon" width="112" />
</p>

<h1 align="center">SnipVR.IQ</h1>

<p align="center">
  <strong>Built for developers ♥ who magically become "video editors" every Friday at 5 PM because the client asked for a quick demo.</strong><br/>
  <sub>Native Rust + Tauri v2 Windows desktop utility for Meta Quest video auto-trimming, QA diagnostics, Wireless ADB, APK sideloading, and Quest App Management.</sub>
</p>

---

## Screenshots (Dark: Synthwave Brutal)

### Trim & Export
![SnipVR.IQ Trim & Export](docs/screenshot_trim_synthwave.png)

### QA Workspace
![SnipVR.IQ QA Workspace](docs/screenshot_qa_synthwave.png)

### Dev Tools (Wireless ADB, APK Sideloader & Quest App Manager)
![SnipVR.IQ Dev Tools](docs/screenshot_dev_synthwave.png)

---

## Key Features

### 1. Trim & Export
- **Strict Meta Quest Auto-Trim**: Automatically trims the opening Meta Quest 3-dot loading screen and the trailing black fade-out frame-accurately.
- **Automated QA Checks**: Flags **OVR Metrics HUD** overlays (`⚠ METRICS ON`) and full-clip **Audio / Silence** issues (`⚠ MUTED` / `⚠ NO AUDIO`) in red before export.
- **Live Cut Preview & Override**: Clickable Start and End frame thumbnails (click to enlarge in a lightbox) plus manual Start/End timestamp override.
- **Live Quest Status Pill**: Displays connection mode (**USB** or **Wi-Fi**), **Battery %**, **Free Storage (GB)**, and latest recording in `/sdcard/Oculus/VideoShots`.
- **Direct Quest Actions**: Browse Quest videos without copying, Pull Latest into a temporary auto-cleaned cache, Copy Latest Screenshot directly to the Windows clipboard, or Direct Pull & Save in one click.

### 2. QA Workspace
- **Pull Today's Media**: One-click pull for today's Quest screenshots and videos into dated QA folders.
- **Per-App Logcat Session Picker**: Bumps the Quest logcat buffer to `16M`, parses app PIDs and Unity/Horizon OS system events into time-duration sessions, and filters out noisy background chatter.
- **Targeted Log Export**: Inspect any session inline and save either the selected session log or the full device logcat.

### 3. Dev Tab
- **Wireless ADB (Wi-Fi)**: Connect Quest via USB once, enable TCP/IP Wireless ADB (`5555`), and unplug to trim videos, pull logs, and sideload builds over Wi-Fi.
- **Global Drag-and-Drop APK Sideloader**: Drop any `.apk` anywhere on the window (or browse from the Dev tab) to install, update, or downgrade (`adb install -r -d`) with a live animated progress bar.
- **Quest App Manager**: Lists installed 3rd-party packages on the headset with live Running/Stopped state plus **Launch**, **Force Stop**, **Clear Data**, and **Uninstall** actions for rapid QA re-testing.

### 4. 11 Neo-Brutalist Themes
- Instant theme switcher saved across sessions (`localStorage`), including **Synthwave Brutal** plus 10 eye-pleasing themes (**8 Dark + 2 Light**: Catppuccin Mocha, Nord Frost, Tokyo Night, Gruvbox Warm, Rose Pine, Dracula Soft, Obsidian Amber, Everforest Dark, Solarized Sand, Paper Mint).

---

## Building on Windows

No Python or Node.js required — only **Rust** (`rustup`) and **Microsoft C++ Build Tools**.

1. Double-click **`build_tauri_windows.bat`** (or run `powershell -ExecutionPolicy Bypass -File build_tauri_windows.ps1`).
2. First build caches Rust crates, FFmpeg, and ADB in `%LocalAppData%\SnipVR_BuildCache` so future rebuilds take seconds instead of minutes.
3. Outputs:
   - Portable binary: `dist\SnipVR.IQ.exe`
   - Windows NSIS Installer: `dist\SnipVR.IQ_2.0.0_x64-setup.exe` (with Neo-Brutalist SnipVR.IQ icon)

---

*Made by SP*
