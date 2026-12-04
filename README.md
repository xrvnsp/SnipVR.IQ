<p align="center">
  <img src="docs/app_icon.png" alt="SnipVR.IQ Neo-Brutalist Icon" width="118" />
</p>

<h1 align="center">SnipVR.IQ (Rust + Tauri v2)</h1>

<p align="center">
  <em>Built for developers ❤️ who magically become "video editors" every Friday at 5 PM because the client asked for a quick demo.</em>
</p>

<p align="center">
  Native <strong>Rust + Tauri v2</strong> Windows desktop app with a bold <strong>Neo-Brutalism</strong> UI (5 switchable themes: 3 Dark + 2 Light) that auto-trims VR/MR recordings, flags QA issues, sideloads APKs via drag-and-drop, and parses per-app Meta Quest run logs.
</p>

---

## Trim & Export (Dark: Synthwave Brutal)

![SnipVR.IQ Trim & Export — Synthwave Brutal](docs/screenshot_trim_synthwave.png)

*Strict Meta Quest 3-dot loading & ending black-fade trimming, live Quest USB status (`Oculus > VideoShots`), 1-click **Copy Latest Screenshot** to clipboard, **Direct Pull, Analyze & Save**, clickable Start/End frame previews, and red QA warnings for **OVR Metrics** & **Muted Audio**.*

---

## QA & APK Sideloader (Dark: Synthwave Brutal)

![SnipVR.IQ QA & APK — Synthwave Brutal](docs/screenshot_qa_synthwave.png)

*Dedicated **QA & APK** workspace featuring **Pull Today's Screenshots**, **Pull Today's Videos**, **Drag-and-Drop APK Sideloading** (`adb install -r -d`), and the **App Run Sessions** log picker (isolating repeated app runs by timestamp & PID with both app/Unity and Horizon OS system events).*

---

## Key Features

- **Pure-Rust Strict 3-Dot & Black-Fade Engine**: Streams 5 fps frames from FFmpeg straight into Rust for fast intro/outro detection, full-clip audio/silence verification, and OVR Metrics HUD detection.
- **Drag-and-Drop Videos & APKs**: Native Tauri v2 drag-and-drop (zero crashes on 64-bit Windows) — drop `.mp4` videos/folders to auto-trim or drop `.apk` files anywhere to sideload directly to your USB-connected Meta Quest.
- **5 Switchable Neo-Brutalist Themes**: 3 Dark (*Cyber Void*, *Midnight Terminal*, *Synthwave Brutal*) + 2 Light (*Cream Brutal*, *Swiss Studio*), saved automatically.
- **Fast Shared Build Cache**: `build_tauri_windows.bat` caches Rust crates, FFmpeg, and Google ADB under `%LocalAppData%\SnipVR_BuildCache` so subsequent rebuilds finish in seconds without duplicating 1 GB.
- **1-Tap GitHub Pusher**: Includes `Push_To_GitHub_S24_Ultra.html` and `rebuild_all.py` for single-commit atomic pushes to `xrvnsp/SnipVR.IQ`.

---

## Quick Start (Windows)

Double-click **`build_tauri_windows.bat`** — it auto-checks Visual Studio C++ Build Tools, Rust, and `tauri-cli`, caches FFmpeg + ADB, and outputs:
- `dist\SnipVR.IQ_2.0.0_x64-setup.exe` (Windows Installer)
- `dist\SnipVR.IQ.exe` (Portable EXE)

---

<p align="center">
  Made by <strong>SP</strong>
</p>
