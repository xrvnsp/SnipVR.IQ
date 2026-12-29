# Changelog

## v2.5.3
- **UI/UX & Accessibility Polish (unslop-anything audit fixes)**:
  - Added visible `:focus-visible` keyboard rings across all interactive elements and removed `outline: none`.
  - Added responsive `@media` overflow/scrolling rules for smaller windows and 125%–200% Windows display scaling, plus `prefers-reduced-motion` support.
  - Added `type="button"`, `aria-label`, and `role="dialog"` attributes across buttons, selects, inputs, and modals, and made the Dev APK/OBB drop zone keyboard-operable (`Enter`/`Space`).
  - Raised sub-11px text to an 11px minimum and fixed `solarized-sand` muted text contrast to pass WCAG AA (5.9:1).
  - Replaced silent empty `catch` blocks with logged warnings and added `escapeHtml()` helper for dynamic HTML rendering.

## v2.5.2
- **Copy Error Button on Error/Warning Popups**: Added a 1-click `Copy Error` / `Copy Details` button to the Neo-Brutalist popup dialog (backed by native Rust clipboard with WebView fallback) so error text can be pasted straight into bug reports or chat.
- **Single-Instance Guard & Already-Open Popup**: Added a Windows named-mutex check on startup so launching SnipVR.IQ while it is already running focuses the existing window, shows an "Already Open" popup, and prevents duplicate windows.

## v2.5.1
- **Fixed Dev Tab & Global Drag-and-Drop**: Restored missing `init()` bootstrap call so native Tauri v2 drag-and-drop (`onDragDropEvent` + `tauri://drag-*` fallback), live progress listeners, and Quest status polling initialize reliably on startup.
- **Floating Drag-and-Drop Hover Overlay**: Added a high-contrast floating drop panel that appears immediately when dragging `.apk`, `.obb`, build folders, or videos over the window, with Dev-tab-specific sideload guidance.

All notable changes to **SnipVR.IQ** are documented in this file.

## [2.5.0] - 2026-12-24
### Added & Improved
- **Precision Milestone Bug Repro Timeline**: When a session contains `[QA_STEP]` lines, Bug Repro Steps now shows strictly those milestones (stripping everything up to `[QA_STEP] `) plus crashes, exceptions, and ANRs—ignoring Unity stack trace lines and noisy non-milestone UI/scene logs while preserving existing heuristics for other apps.
- **Step-to-Step Time Deltas**: Computes and displays elapsed time between consecutive steps (e.g. `+5.2s`, `+1m 05s`) in both the UI modal and Markdown export.
- **On-Device Persistent Log Fallback & Deduplication**: Reads persistent on-device client log files via ADB when the logcat ring buffer has rolled over (handling midnight rollover, privacy-filtering strictly to `[QA_STEP]`, `[ERROR]`, and `[FATAL]` lines, extracting App Version from the log header into Markdown, and deduplicating identical steps across both sources).
- **Unit Tests**: Added Rust unit tests covering logcat milestone parsing, persistent client log midnight rollover + privacy filtering + version extraction, dual-source deduplication, and legacy app heuristics (run automatically via `cargo test` in GitHub Actions).

## [2.4.1] - 2026-12-24
### Fixed
- **Unity Split Application Binary OBB Renaming**: Automatically detects Unity's `<AppName>.main.obb` / `<AppName>.patch.obb` companion files, reads the installed app's exact `versionCode` from Quest (`dumpsys package`), cleans stale `.obb` files in `/sdcard/Android/obb/<package>/`, and renames on push to Android's required `main.<versionCode>.<package>.obb` format so the app always reads the new OBB.

## [2.4.0] - 2026-12-23
### Added
- **Full APK + OBB Sideloading**: Drag & drop `.apk`, `.obb`, both together, or a full build folder into the Dev tab (or click **Browse APK / OBB** / **Install Build Folder**). Automatically installs `.apk` (`adb install -r -d`), auto-detects matching companion `.obb` files, creates `/sdcard/Android/obb/<package>/`, pushes all `.obb` files, and auto-launches the app only after OBB transfer finishes.

## [2.3.2] - 2026-12-21
### Fixed
- **QA Folder Navigation & Date Mismatch**: Replaced JS UTC date path building with a dedicated Rust `cmd_open_qa_folder` command that uses local time, normalizes Windows backslashes for `explorer.exe`, and falls back to the default `Videos\SnipVR.IQ` directory if `export_dir` is empty.
- **Session Logs Saving Directly to QA Folder**: `Save Selected Session Log` now writes directly into `QA\YYYY-MM-DD\Logs` (instead of a Windows Save dialog that could fall back to `Documents` when the subfolder didn't exist yet) and sanitizes multi-PID filenames.
- **Live Debug Log (Start/Stop) Reliability**: Targeted the active Quest device (`adb -s <device>`), flushed every 20 lines, added a clean flush wait on Stop, and guarded against empty `export_dir` so live recordings always save into `QA\YYYY-MM-DD\Logs`.

## [2.3.1] - 2026-12-17
### Added
- **Session-wise vs. Coupled QA Logs Toggle**: Defaulted QA app logs back to **Session-wise** (separating distinct runs like 1–2 PM and 4–5 PM into their own rows) and added a **`Couple same-app runs`** toggle in the QA bar (saved automatically) so QA can switch between Session-wise and Coupled (Start → End) anytime.

## [2.3.0] - 2026-12-14
### Added
- **QA / DEV Onboarding & Profile Switcher**: First-run Neo-Brutalist onboarding modal lets users enter their name and pick their role (**QA** or **DEV**), automatically landing them in their role's tab and saving preferences locally (click the top-bar profile pill anytime to rename or switch roles).
- **Live Time-of-Day Greeting**: Displays a dynamic **Good morning / Good afternoon / Good evening, `<Name>`** greeting in the header profile pill and workspace status bar, updating automatically throughout the day.
- **Rust-Backed Auto-Update Prompt & Version Badge**: Added `cmd_check_update` (native TLS 1.2 + `User-Agent` header), visible `RUST · v2.3.0` header badge, manual `↻` Check Updates button, periodic 30-minute checks, and an automatic Neo-Brutalist **"Update Available"** popup with 1-click **Update Now** / **Later**.

## [2.2.2] - 2026-12-14
### Added & Improved
- **Coupled App Log Sessions (Start → End)**: Merged fragmented spans for the same app package on the same date into one continuous start-to-end log session (tracking multiple PIDs if restarted).
- **QA Date Filter**: Added a `DATE:` dropdown in the QA tab to filter app log sessions by date (e.g. `All Dates`, `Dec 14 (12-14) · Today`).
- **Clear Neo-Brutalist Selection UI**: Added a `✓ ACTIVE` / `SELECT` column, strong yellow outline + mint left accent bar that stands out even on red error rows, and a live `✓ SELECTED: <package>` pill in the QA bar.

## [2.2.1] - 2026-12-11
### Fixed
- **QA Logcat Scan Hang / Slowness**: Replaced per-line regex compilation in `parse_ts_sec` with a zero-allocation timestamp parser, added fast substring guards before regex matching, eliminated per-line `Vec` allocations, targeted the active Quest device ID (`-s`), and added a 25-second ADB timeout so pulling 16 MB Quest logcats finishes in under a second instead of stalling.

## [2.2.0] - 2026-12-10
### Added
- **Neo-Brutalist Themed Popups**: Replaced native Windows `message`/`ask` dialogs with custom in-app Neo-Brutalist popups synced to the active theme, with color-coded status headers, selectable text, and keyboard shortcuts.
- **Dev Tab APK Drag & Drop Area**: Added a dedicated drag-and-drop box inside the Dev tab's APK Sideloader card for installing and auto-launching `.apk` builds on Meta Quest.
- **QA Bug Repro Timeline**: Added a one-click **Bug Repro Steps** extractor in the QA tab that builds a chronological numbered step list from session logs (including `[QA_STEP]` tags, scene loads, UI actions, lifecycle, network, and crashes/errors) with Copy for Ticket and Save to QA.

## [2.1.0] - 2026-12-08

### Added
- **Clean 3-Tab Workspace:** Reorganized UI into **Trim & Export**, **QA**, and **Dev** tabs with a compact live Quest status pill (**USB / Wi-Fi**, **Battery %**, **Free Storage GB**, and latest video count).
- **Dev Tab & Quest App Manager:** One-click **Wireless ADB (Wi-Fi)** enable/disconnect, global drag-and-drop **APK Sideloader** (`adb install -r -d`) with automatic app launch after install, and **Quest App Manager** sorted by latest installed (with `LATEST INSTALLED` badge, `RUNNING`/`STOPPED` state, and Launch / Force Stop / Clear Data / Uninstall controls).
- **QA `<49 MB` Video Compression:** 2-pass `libx264` compression targeting strictly under 49 MB for upload limits, with progressive resolution/FPS scaling for long recordings, automatic overshoot correction, and an optional auto-compress toggle for pulled videos (saved inside `QA/YYYY-MM-DD/Videos`).
- **QA Live Debug Log Stream:** `Start / Stop Live Debug Log` streams `adb logcat -v threadtime` directly to disk with near-zero RAM growth and live line/MB counters.
- **Single-Track Dual-Handle Log Trimmer:** Trim any captured app log session with two draggable handles on a single bar, live MB size & space-saved estimates, saving straight into `QA/YYYY-MM-DD/Logs`.
- **Resizable Cut Preview:** Drag the vertical splitter sideways to enlarge Start & End preview frames (width persisted across sessions).
- **11 Neo-Brutalist Themes & High-Legibility Icon:** Synthwave Brutal + 10 eye-pleasing dark/light themes, plus high-contrast Neon Mint VR Scissors icon wired to both `.exe` and NSIS installer.
- **Automated Releases & Update Check:** GitHub Actions release workflow (`.github/workflows/release.yml`), `bump_version.ps1` helper, and automatic in-app GitHub Release update notification pill.

### Fixed
- **Lower RAM Footprint:** Logcat scanning now runs only on the **QA** tab, writes raw logcat to disk instead of RAM, sends only a 400-line preview to WebView2, and frees log memory when switching tabs.
- **`adb.exe` Overwrite Lock:** Added NSIS pre-install hook (`installer_hooks.nsh`), `adb kill-server` on app exit, and automatic process stop in `build_tauri_windows.ps1`.
- **Readable Quest Video Dates:** Quest VideoShots picker now displays human-readable dates and times alongside file sizes.

## [2.0.0] - 2026-12-04

### Added
- Initial native **Rust + Tauri v2** Windows port of SnipVR.IQ with strict Meta Quest 3-dot intro & black-fade outro trimming, OVR Metrics HUD & audio QA checks, Quest USB video/screenshot tools, and shared Cargo build caching.
