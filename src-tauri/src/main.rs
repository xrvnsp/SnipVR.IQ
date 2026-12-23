#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adb;
mod analyzer;

use adb::{AppLogSession, LogScanResponse, QuestAppItem, QuestStatus, QuestVideoItem};
use analyzer::{AnalysisResult, CompressResult};
use chrono::Local;
use serde::Serialize;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, State};

#[derive(Debug, Clone, Serialize)]
struct LiveLogStatus {
    active: bool,
    output_path: Option<String>,
    lines: u64,
    bytes: u64,
}

struct AppState {
    temp_dir: PathBuf,
    last_sessions: Mutex<Vec<AppLogSession>>,
    live_child: Arc<Mutex<Option<Child>>>,
    live_active: Arc<AtomicBool>,
    live_path: Mutex<Option<String>>,
    live_lines: Arc<AtomicU64>,
    live_bytes: Arc<AtomicU64>,
}

#[tauri::command]
fn get_default_export_dir() -> String {
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".into());
    PathBuf::from(home)
        .join("Videos")
        .join("SnipVR.IQ")
        .to_string_lossy()
        .to_string()
}

fn resolve_export_dir(export_dir: &str) -> PathBuf {
    let trimmed = export_dir.trim();
    if trimmed.is_empty() {
        PathBuf::from(get_default_export_dir())
    } else {
        PathBuf::from(trimmed)
    }
}

fn normalize_win_path(p: &Path) -> String {
    let s = p.to_string_lossy().to_string();
    #[cfg(windows)]
    {
        return s.replace('/', "\\");
    }
    #[cfg(not(windows))]
    {
        s
    }
}



#[tauri::command]
async fn cmd_check_update() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(windows)]
        {
            let mut cmd = Command::new("powershell");
            analyzer::hide_console(&mut cmd);
            let script = "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; $r = Invoke-WebRequest -Uri 'https://api.github.com/repos/xrvnsp/SnipVR.IQ/releases/latest' -Headers @{ 'User-Agent' = 'SnipVR.IQ'; 'Accept' = 'application/vnd.github+json' } -UseBasicParsing -TimeoutSec 15; Write-Output $r.Content";
            let out = cmd
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", script])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .output()
                .map_err(|e| format!("Update check failed: {e}"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                return Err(format!("GitHub API error: {}", err.trim()));
            }
            return Ok(String::from_utf8_lossy(&out.stdout).to_string());
        }
        #[cfg(not(windows))]
        {
            Err("Update check only supported on Windows.".into())
        }
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
async fn cmd_download_and_install_update(
    app: AppHandle,
    download_url: String,
    file_name: String,
) -> Result<(), String> {
    if !download_url.starts_with("https://github.com/xrvnsp/SnipVR.IQ/releases/") {
        return Err("Update URL must point to xrvnsp/SnipVR.IQ GitHub Releases.".into());
    }
    let safe_name: String = file_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' { c } else { '_' })
        .collect();
    let dest = std::env::temp_dir().join(format!("SnipVR_Update_{}", safe_name));
    let dest_str = dest.to_string_lossy().to_string();

    let url_clone = download_url.clone();
    let dest_clone = dest_str.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // Use built-in Windows curl.exe (fast, zero extra crates), fallback to PowerShell Invoke-WebRequest
        let mut c = Command::new("curl.exe");
        analyzer::hide_console(&mut c);
        let ok = c
            .args(["-L", "--fail", "--silent", "--show-error", "-o", &dest_clone, &url_clone])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);

        if !ok {
            let mut ps = Command::new("powershell.exe");
            analyzer::hide_console(&mut ps);
            let out = ps
                .args([
                    "-NoProfile",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-Command",
                    &format!("Invoke-WebRequest -Uri '{}' -OutFile '{}'", url_clone, dest_clone),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .output()
                .map_err(|e| format!("Failed to download installer: {e}"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                return Err(format!("Download failed: {}", err.trim()));
            }
        }
        if !Path::new(&dest_clone).is_file() {
            return Err("Downloaded installer file was not found.".into());
        }
        Ok::<(), String>(())
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))??;

    // Launch the downloaded NSIS installer (its pre-install hook cleanly stops adb.exe & snipvr-iq.exe)
    Command::new(&dest_str)
        .spawn()
        .map_err(|e| format!("Failed to launch update installer: {e}"))?;

    // Exit current instance so installer upgrades cleanly
    app.exit(0);
    Ok(())
}

#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("Invalid URL".into());
    }
    #[cfg(windows)]
    {
        Command::new("explorer")
            .arg(&url)
            .spawn()
            .map_err(|e| format!("Failed to open URL: {e}"))?;
    }
    Ok(())
}

#[tauri::command]
fn open_folder(path: String) -> Result<(), String> {
    let target = resolve_export_dir(&path);
    fs::create_dir_all(&target).map_err(|e| format!("Failed to create folder: {e}"))?;
    let win_path = normalize_win_path(&target);
    #[cfg(windows)]
    {
        Command::new("explorer")
            .arg(&win_path)
            .spawn()
            .map_err(|e| format!("Failed to open folder: {e}"))?;
    }
    Ok(())
}

#[tauri::command]
fn cmd_open_qa_folder(export_dir: String) -> Result<String, String> {
    let today = Local::now().format("%Y-%m-%d").to_string();
    let qa_dir = resolve_export_dir(&export_dir).join("QA").join(today);
    fs::create_dir_all(&qa_dir).map_err(|e| format!("Failed to create QA folder: {e}"))?;
    let win_path = normalize_win_path(&qa_dir);
    #[cfg(windows)]
    {
        Command::new("explorer")
            .arg(&win_path)
            .spawn()
            .map_err(|e| format!("Failed to open QA folder: {e}"))?;
    }
    Ok(win_path)
}

#[tauri::command]
fn expand_video_paths(paths: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for p in paths {
        let path = Path::new(&p);
        if path.is_dir() {
            if let Ok(entries) = fs::read_dir(path) {
                let mut files: Vec<String> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|fp| {
                        fp.is_file()
                            && matches!(
                                fp.extension().and_then(|s| s.to_str()).map(|s| s.to_lowercase()).as_deref(),
                                Some("mp4" | "mov" | "mkv" | "avi")
                            )
                    })
                    .map(|fp| fp.to_string_lossy().to_string())
                    .collect();
                files.sort();
                out.extend(files);
            }
        } else if path.is_file() {
            if matches!(
                path.extension().and_then(|s| s.to_str()).map(|s| s.to_lowercase()).as_deref(),
                Some("mp4" | "mov" | "mkv" | "avi")
            ) {
                out.push(p);
            }
        }
    }
    out
}

#[tauri::command]
async fn cmd_analyze_video(app: AppHandle, video_path: String) -> Result<AnalysisResult, String> {
    tauri::async_runtime::spawn_blocking(move || analyzer::analyze_video(&app, &video_path))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
async fn cmd_get_frame_thumb(app: AppHandle, video_path: String, time_sec: f64) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let ffmpeg = analyzer::find_binary(&app, "ffmpeg.exe");
        Ok(analyzer::extract_frame_jpeg_b64(&ffmpeg, &video_path, time_sec))
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}


#[tauri::command]
async fn cmd_compress_video_49mb(
    app: AppHandle,
    state: State<'_, AppState>,
    input_path: String,
    export_dir: String,
    target_mb: Option<f64>,
) -> Result<CompressResult, String> {
    let p = Path::new(&input_path);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "video".into());
    let today = Local::now().format("%Y-%m-%d").to_string();
    let qa_vid_dir = resolve_export_dir(&export_dir).join("QA").join(today).join("Videos");
    let _ = fs::create_dir_all(&qa_vid_dir);
    let out_path = qa_vid_dir
        .join(format!("{}_49mb.mp4", stem))
        .to_string_lossy()
        .to_string();
    let tdir = state.temp_dir.clone();
    let limit = target_mb.unwrap_or(49.0);

    tauri::async_runtime::spawn_blocking(move || {
        analyzer::compress_video_to_target_mb(&app, &tdir, &input_path, &out_path, limit)
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
async fn cmd_trim_video(
    app: AppHandle,
    input_path: String,
    output_path: String,
    start_sec: f64,
    end_sec: f64,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        analyzer::trim_video(&app, &input_path, &output_path, start_sec, end_sec)
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
async fn cmd_quest_status(app: AppHandle) -> QuestStatus {
    tauri::async_runtime::spawn_blocking(move || adb::get_quest_status(&app))
        .await
        .unwrap_or(QuestStatus {
            connected: false,
            device_id: None,
            is_wireless: false,
            battery_pct: None,
            free_storage_gb: None,
            latest_video: None,
            total_videos: 0,
        })
}

#[tauri::command]
async fn cmd_list_quest_videos(app: AppHandle) -> Result<Vec<QuestVideoItem>, String> {
    tauri::async_runtime::spawn_blocking(move || adb::list_quest_videos(&app))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
async fn cmd_pull_quest_videos_temp(
    app: AppHandle,
    state: State<'_, AppState>,
    filenames: Vec<String>,
) -> Result<Vec<String>, String> {
    let dest = state.temp_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        adb::pull_quest_files(&app, "/sdcard/Oculus/VideoShots", &filenames, &dest)
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
async fn cmd_enable_wireless_adb(app: AppHandle) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || adb::enable_wireless_adb(&app))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
async fn cmd_disconnect_wireless_adb(app: AppHandle) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || adb::disconnect_wireless_adb(&app))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
async fn cmd_list_quest_apps(app: AppHandle, filter_prefix: String) -> Result<Vec<QuestAppItem>, String> {
    tauri::async_runtime::spawn_blocking(move || adb::list_quest_apps(&app, &filter_prefix))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
async fn cmd_quest_app_action(app: AppHandle, package: String, action: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || adb::quest_app_action(&app, &package, &action))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
async fn cmd_install_packages(app: AppHandle, paths: Vec<String>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || adb::install_packages_to_quest(&app, &paths))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
fn cmd_paths_have_installables(paths: Vec<String>) -> bool {
    for raw in paths {
        let p = Path::new(&raw);
        if p.is_file() {
            if matches!(
                p.extension().and_then(|s| s.to_str()).map(|s| s.to_lowercase()).as_deref(),
                Some("apk" | "obb")
            ) {
                return true;
            }
        } else if p.is_dir() {
            if let Ok(entries) = fs::read_dir(p) {
                for e in entries.flatten() {
                    let fp = e.path();
                    if fp.is_file()
                        && matches!(
                            fp.extension().and_then(|s| s.to_str()).map(|s| s.to_lowercase()).as_deref(),
                            Some("apk" | "obb")
                        )
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

#[tauri::command]
async fn cmd_install_apk(app: AppHandle, apk_path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || adb::install_apk_to_quest(&app, &apk_path))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
async fn cmd_copy_latest_screenshot(app: AppHandle, state: State<'_, AppState>) -> Result<String, String> {
    let dest = state.temp_dir.clone();
    tauri::async_runtime::spawn_blocking(move || adb::copy_latest_quest_screenshot(&app, &dest))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
async fn cmd_qa_pull_todays_media(
    app: AppHandle,
    media_type: String,
    export_dir: String,
) -> Result<Vec<String>, String> {
    let today = Local::now().format("%Y-%m-%d").to_string();
    let (remote, exts, sub): (&str, Vec<&str>, &str) = if media_type == "screenshots" {
        ("/sdcard/Oculus/Screenshots", vec![".jpg", ".jpeg", ".png"], "Screenshots")
    } else {
        ("/sdcard/Oculus/VideoShots", vec![".mp4"], "Videos")
    };
    let dest = resolve_export_dir(&export_dir).join("QA").join(today).join(sub);
    tauri::async_runtime::spawn_blocking(move || adb::pull_todays_quest_media(&app, remote, &exts, &dest))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
async fn cmd_qa_scan_sessions(
    app: AppHandle,
    state: State<'_, AppState>,
    include_system: bool,
    couple_sessions: Option<bool>,
) -> Result<LogScanResponse, String> {
    let couple = couple_sessions.unwrap_or(false);
    let (resp, raw) = tauri::async_runtime::spawn_blocking(move || {
        adb::scan_quest_app_sessions(&app, include_system, couple)
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))??;

    // Write full raw logcat to temp file on disk instead of holding 16MB in RAM
    let raw_file = state.temp_dir.join("last_raw_logcat.txt");
    let _ = fs::write(&raw_file, raw.join("\n"));
    drop(raw);

    // Keep full session lines in Rust for saving, but send only the last 400 preview lines to WebView2
    let mut ui_sessions = Vec::with_capacity(resp.sessions.len());
    for s in &resp.sessions {
        let preview_lines = if s.lines.len() > 400 {
            s.lines[s.lines.len() - 400..].to_vec()
        } else {
            s.lines.clone()
        };
        ui_sessions.push(AppLogSession {
            package: s.package.clone(),
            pid: s.pid.clone(),
            start_ts: s.start_ts.clone(),
            end_ts: s.end_ts.clone(),
            duration_str: s.duration_str.clone(),
            line_count: s.line_count,
            error_count: s.error_count,
            is_skillveri: s.is_skillveri,
            lines: preview_lines,
        });
    }

    if let Ok(mut s) = state.last_sessions.lock() {
        *s = resp.sessions;
    }

    Ok(LogScanResponse {
        sessions: ui_sessions,
        total_buffer_lines: resp.total_buffer_lines,
    })
}

#[tauri::command]
fn cmd_qa_clear_cache(state: State<'_, AppState>) {
    if let Ok(mut s) = state.last_sessions.lock() {
        s.clear();
        s.shrink_to_fit();
    }
    let _ = fs::remove_file(state.temp_dir.join("last_raw_logcat.txt"));
}


#[derive(Debug, Clone, Serialize)]
struct LogTrimPoint {
    index: usize,
    ts: String,
    cum_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
struct LogTrimInfo {
    package: String,
    pid: String,
    start_ts: String,
    end_ts: String,
    duration_str: String,
    total_lines: usize,
    total_bytes: u64,
    points: Vec<LogTrimPoint>,
}

#[derive(Debug, Clone, Serialize)]
struct TrimLogSaveResult {
    output_path: String,
    line_count: usize,
    saved_mb: f64,
    original_mb: f64,
}

fn extract_log_ts(line: &str) -> String {
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() >= 2 && parts[1].contains(':') {
        parts[1].split('.').next().unwrap_or(parts[1]).to_string()
    } else {
        String::new()
    }
}

#[tauri::command]
fn cmd_qa_get_session_trim_info(
    state: State<'_, AppState>,
    session_index: usize,
) -> Result<LogTrimInfo, String> {
    let sessions = state.last_sessions.lock().map_err(|_| "Lock error")?;
    let s = sessions.get(session_index).ok_or("Invalid session index. Pull app logs first.")?;
    let total_lines = s.lines.len();
    if total_lines == 0 {
        return Err("Selected session has no log lines to trim.".into());
    }

    let mut cum: Vec<u64> = Vec::with_capacity(total_lines);
    let mut acc: u64 = 0;
    for ln in &s.lines {
        acc += (ln.len() as u64) + 1;
        cum.push(acc);
    }
    let total_bytes = acc;

    let steps = 100usize;
    let mut points = Vec::with_capacity(steps + 1);
    for step in 0..=steps {
        let idx = if total_lines == 1 {
            0
        } else {
            ((step * (total_lines - 1)) / steps).min(total_lines - 1)
        };
        let ts = extract_log_ts(&s.lines[idx]);
        let ts_final = if ts.is_empty() {
            if step == 0 { s.start_ts.clone() } else { s.end_ts.clone() }
        } else {
            ts
        };
        points.push(LogTrimPoint {
            index: idx,
            ts: ts_final,
            cum_bytes: cum[idx],
        });
    }

    Ok(LogTrimInfo {
        package: s.package.clone(),
        pid: s.pid.clone(),
        start_ts: s.start_ts.clone(),
        end_ts: s.end_ts.clone(),
        duration_str: s.duration_str.clone(),
        total_lines,
        total_bytes,
        points,
    })
}

#[tauri::command]
fn cmd_qa_save_trimmed_session(
    state: State<'_, AppState>,
    session_index: usize,
    start_idx: usize,
    end_idx: usize,
    export_dir: String,
) -> Result<TrimLogSaveResult, String> {
    let sessions = state.last_sessions.lock().map_err(|_| "Lock error")?;
    let s = sessions.get(session_index).ok_or("Invalid session index")?;
    if s.lines.is_empty() {
        return Err("Selected session has no log lines.".into());
    }

    let total_bytes: u64 = s.lines.iter().map(|l| (l.len() as u64) + 1).sum();
    let lo = start_idx.min(s.lines.len() - 1);
    let hi = end_idx.min(s.lines.len() - 1).max(lo);
    let slice = &s.lines[lo..=hi];

    let trim_start_ts = extract_log_ts(&slice[0]);
    let trim_end_ts = extract_log_ts(&slice[slice.len() - 1]);
    let s_label = if trim_start_ts.is_empty() { s.start_ts.clone() } else { trim_start_ts };
    let e_label = if trim_end_ts.is_empty() { s.end_ts.clone() } else { trim_end_ts };

    let today = Local::now().format("%Y-%m-%d").to_string();
    let stamp = Local::now().format("%H%M%S").to_string();
    let dest_dir = resolve_export_dir(&export_dir).join("QA").join(today).join("Logs");
    fs::create_dir_all(&dest_dir).map_err(|e| format!("Failed to create QA Logs folder: {e}"))?;

    let safe_pkg: String = s
        .package
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' { c } else { '_' })
        .collect();
    let out_path = dest_dir.join(format!("{}_trimmed_PID{}_{}.txt", safe_pkg, s.pid, stamp));

    let header = format!(
        "# App: {} (PID {})\n# Trimmed Window: {} -> {} (Full Session: {} -> {}, {})\n# Lines: {} of {}\n\n",
        s.package, s.pid, s_label, e_label, s.start_ts, s.end_ts, s.duration_str, slice.len(), s.lines.len()
    );
    let body = header + &slice.join("\n");
    let saved_bytes = body.len() as u64;
    fs::write(&out_path, body).map_err(|e| format!("Failed to write trimmed log: {e}"))?;

    Ok(TrimLogSaveResult {
        output_path: out_path.to_string_lossy().to_string(),
        line_count: slice.len(),
        saved_mb: ((saved_bytes as f64) / (1024.0 * 1024.0) * 100.0).round() / 100.0,
        original_mb: ((total_bytes as f64) / (1024.0 * 1024.0) * 100.0).round() / 100.0,
    })
}


#[derive(Debug, Clone, Serialize)]
struct ReproStep {
    step_num: usize,
    ts: String,
    category: String,
    summary: String,
    is_error: bool,
}

#[derive(Debug, Clone, Serialize)]
struct ReproReport {
    package: String,
    pid: String,
    window: String,
    duration_str: String,
    steps: Vec<ReproStep>,
    markdown: String,
}

#[tauri::command]
fn cmd_qa_extract_repro_steps(
    state: State<'_, AppState>,
    session_index: usize,
) -> Result<ReproReport, String> {
    let sessions = state.last_sessions.lock().map_err(|_| "Lock error")?;
    let s = sessions
        .get(session_index)
        .ok_or("Invalid session index. Pull app logs first.")?;

    let mut steps: Vec<ReproStep> = Vec::new();
    let mut last_sig = String::new();

    for ln in &s.lines {
        let low = ln.to_lowercase();
        let ts = extract_log_ts(ln);
        // Extract message portion after tag:
        let msg = if let Some(pos) = ln.find(": ") {
            ln[pos + 2..].trim()
        } else {
            ln.trim()
        };
        if msg.is_empty() {
            continue;
        }

        let (cat, is_err): (Option<&str>, bool) = if low.contains("[qa_step]") || low.contains("qa_step") {
            (Some("QA STEP"), false)
        } else if low.contains("fatal exception")
            || low.contains("fatal signal")
            || low.contains("anr in ")
            || low.contains("nullreferenceexception")
            || low.contains("exception:")
            || low.contains("unhandled")
            || low.contains("crash")
            || low.contains("outofmemory")
        {
            (Some("CRASH / ERROR"), true)
        } else if low.contains("start u0")
            || low.contains("displayed ")
            || low.contains("onapplicationpause")
            || low.contains("onapplicationfocus")
            || low.contains("activityresumed")
        {
            (Some("APP LIFECYCLE"), false)
        } else if low.contains("scenemanager")
            || low.contains("loadscene")
            || low.contains("loading scene")
            || low.contains("loaded scene")
            || low.contains("unloadtime:")
            || low.contains("loadlevel")
        {
            (Some("SCENE"), false)
        } else if low.contains("onclick")
            || low.contains("button")
            || low.contains("clicked")
            || low.contains("pressed")
            || low.contains("selected")
            || low.contains("opened ")
            || low.contains("screen")
            || low.contains("panel")
            || low.contains("dialog")
            || low.contains("menu")
        {
            (Some("UI ACTION"), false)
        } else if low.contains("http")
            || low.contains("api/")
            || low.contains("login")
            || low.contains("auth")
            || low.contains("license")
            || low.contains("token")
            || low.contains("timeout")
            || low.contains("socket")
            || low.contains("network")
        {
            (Some("NETWORK / AUTH"), low.contains("fail") || low.contains("error") || low.contains("timeout"))
        } else if low.contains("thermal")
            || low.contains("lowmemory")
            || low.contains("guardian")
            || low.contains("boundary")
            || low.contains("tracking lost")
            || low.contains("permission")
        {
            (Some("HEADSET / OS"), low.contains("thermal") || low.contains("lowmemory"))
        } else {
            let parts: Vec<&str> = ln.split_whitespace().collect();
            let level = parts.get(4).copied().unwrap_or("");
            if level == "E" || level == "F" {
                (Some("ERROR"), true)
            } else {
                (None, false)
            }
        };

        if let Some(category) = cat {
            let short_msg: String = msg.chars().take(160).collect();
            let sig = format!("{}|{}", category, short_msg);
            if sig == last_sig {
                continue;
            }
            last_sig = sig;
            steps.push(ReproStep {
                step_num: steps.len() + 1,
                ts: if ts.is_empty() { s.start_ts.clone() } else { ts },
                category: category.to_string(),
                summary: short_msg,
                is_error: is_err,
            });
            if steps.len() >= 250 {
                break;
            }
        }
    }

    let window = format!("{} -> {}", s.start_ts, s.end_ts);
    let mut md = format!(
        "### Bug Repro Timeline — `{}` (PID {})\n- **Session:** {} ({})\n- **Extracted Events:** {}\n\n",
        s.package, s.pid, window, s.duration_str, steps.len()
    );
    if steps.is_empty() {
        md.push_str("_No high-signal lifecycle, scene, UI, or error steps found in this session's logs. Tip: add `Debug.Log(\"[QA_STEP] ...\")` in Unity for exact button/screen trails._\n");
    } else {
        for st in &steps {
            let prefix = if st.is_error { "⚠ " } else { "" };
            md.push_str(&format!(
                "{}. `[{}]` **{}** — {}{}\n",
                st.step_num, st.ts, st.category, prefix, st.summary
            ));
        }
    }

    Ok(ReproReport {
        package: s.package.clone(),
        pid: s.pid.clone(),
        window,
        duration_str: s.duration_str.clone(),
        steps,
        markdown: md,
    })
}

#[tauri::command]
fn cmd_qa_save_repro_steps(
    package: String,
    markdown: String,
    export_dir: String,
) -> Result<String, String> {
    let today = Local::now().format("%Y-%m-%d").to_string();
    let stamp = Local::now().format("%H%M%S").to_string();
    let dest_dir = resolve_export_dir(&export_dir).join("QA").join(today).join("Logs");
    fs::create_dir_all(&dest_dir).map_err(|e| format!("Failed to create QA Logs folder: {e}"))?;
    let safe_pkg: String = package
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' { c } else { '_' })
        .collect();
    let out_path = dest_dir.join(format!("{}_repro_steps_{}.md", safe_pkg, stamp));
    fs::write(&out_path, markdown).map_err(|e| format!("Failed to save repro steps: {e}"))?;
    Ok(out_path.to_string_lossy().to_string())
}

#[tauri::command]
fn cmd_qa_save_session(
    state: State<'_, AppState>,
    session_index: usize,
    export_dir: String,
) -> Result<(usize, String), String> {
    let sessions = state.last_sessions.lock().map_err(|_| "Lock error")?;
    let s = sessions.get(session_index).ok_or("Invalid session index")?;
    let today = Local::now().format("%Y-%m-%d").to_string();
    let dest_dir = resolve_export_dir(&export_dir).join("QA").join(today).join("Logs");
    fs::create_dir_all(&dest_dir).map_err(|e| format!("Failed to create QA Logs folder: {e}"))?;
    let safe_pkg: String = s.package.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' { c } else { '_' }).collect();
    let safe_ts: String = s.start_ts.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let safe_pid: String = s.pid.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let out_path = dest_dir.join(format!("{}_{}_PID{}.txt", safe_pkg, safe_ts, safe_pid));
    let header = format!(
        "# App: {} (PID {})\n# Session: {} -> {} ({})\n# Lines: {} | Errors: {}\n\n",
        s.package, s.pid, s.start_ts, s.end_ts, s.duration_str, s.line_count, s.error_count
    );
    fs::write(&out_path, header + &s.lines.join("\n"))
        .map_err(|e| format!("Failed to write log file: {e}"))?;
    Ok((s.line_count, normalize_win_path(&out_path)))
}

#[tauri::command]
fn cmd_qa_save_full_log(state: State<'_, AppState>, export_dir: String) -> Result<String, String> {
    let raw_file = state.temp_dir.join("last_raw_logcat.txt");
    if !raw_file.is_file() {
        return Err("No logcat buffer loaded yet. Open the QA tab or click 'Pull Last App Run Logs' first.".into());
    }
    let today = Local::now().format("%Y-%m-%d").to_string();
    let stamp = Local::now().format("%Y%m%d_%H%M%S").to_string();
    let dest_dir = resolve_export_dir(&export_dir).join("QA").join(today).join("Logs");
    let _ = fs::create_dir_all(&dest_dir);
    let out_path = dest_dir.join(format!("full_device_logcat_{}.txt", stamp));
    fs::copy(&raw_file, &out_path).map_err(|e| format!("Failed to save full log: {e}"))?;
    Ok(out_path.to_string_lossy().to_string())
}


#[tauri::command]
fn cmd_qa_start_live_log(
    app: AppHandle,
    state: State<'_, AppState>,
    export_dir: String,
) -> Result<String, String> {
    if state.live_active.load(Ordering::Relaxed) {
        return Err("Live debug log stream is already running.".into());
    }
    let dev_id = adb::ensure_quest_connected(&app)?;

    let today = Local::now().format("%Y-%m-%d").to_string();
    let stamp = Local::now().format("%Y%m%d_%H%M%S").to_string();
    let dest_dir = resolve_export_dir(&export_dir).join("QA").join(today).join("Logs");
    fs::create_dir_all(&dest_dir).map_err(|e| format!("Failed to create log folder: {e}"))?;
    let out_path = dest_dir.join(format!("live_debug_log_{}.txt", stamp));
    let out_path_str = normalize_win_path(&out_path);

    let file = File::create(&out_path).map_err(|e| format!("Failed to create log file: {e}"))?;
    let adb_bin = analyzer::find_binary(&app, "adb.exe");

    let mut cmd = Command::new(&adb_bin);
    analyzer::hide_console(&mut cmd);
    let mut child = cmd
        .args(["-s", &dev_id, "logcat", "-v", "threadtime"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to start adb logcat stream: {e}"))?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Failed to capture adb logcat stdout".to_string())?;

    state.live_lines.store(0, Ordering::Relaxed);
    state.live_bytes.store(0, Ordering::Relaxed);
    state.live_active.store(true, Ordering::Relaxed);
    if let Ok(mut p) = state.live_path.lock() {
        *p = Some(out_path_str.clone());
    }
    if let Ok(mut c) = state.live_child.lock() {
        *c = Some(child);
    }

    let lines_ctr = Arc::clone(&state.live_lines);
    let bytes_ctr = Arc::clone(&state.live_bytes);
    let active_flag = Arc::clone(&state.live_active);

    std::thread::spawn(move || {
        let mut reader = BufReader::with_capacity(64 * 1024, stdout);
        let mut writer = BufWriter::with_capacity(64 * 1024, file);
        let mut line_buf = String::with_capacity(512);
        let mut since_flush = 0u32;

        while active_flag.load(Ordering::Relaxed) {
            line_buf.clear();
            match reader.read_line(&mut line_buf) {
                Ok(0) => break,
                Ok(n) => {
                    if line_buf.contains("MessageExecutionMonitor") {
                        continue;
                    }
                    if writer.write_all(line_buf.as_bytes()).is_ok() {
                        lines_ctr.fetch_add(1, Ordering::Relaxed);
                        bytes_ctr.fetch_add(n as u64, Ordering::Relaxed);
                        since_flush += 1;
                        if since_flush >= 20 {
                            let _ = writer.flush();
                            since_flush = 0;
                        }
                    }
                }
                Err(_) => break,
            }
        }
        let _ = writer.flush();
        active_flag.store(false, Ordering::Relaxed);
    });

    Ok(out_path_str)
}

#[tauri::command]
fn cmd_qa_live_log_status(state: State<'_, AppState>) -> LiveLogStatus {
    let output_path = state.live_path.lock().ok().and_then(|p| p.clone());
    LiveLogStatus {
        active: state.live_active.load(Ordering::Relaxed),
        output_path,
        lines: state.live_lines.load(Ordering::Relaxed),
        bytes: state.live_bytes.load(Ordering::Relaxed),
    }
}

#[tauri::command]
fn cmd_qa_stop_live_log(state: State<'_, AppState>) -> Result<LiveLogStatus, String> {
    state.live_active.store(false, Ordering::Relaxed);
    if let Ok(mut guard) = state.live_child.lock() {
        if let Some(mut child) = guard.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    // Give the writer thread a moment to flush remaining buffered lines to disk
    std::thread::sleep(std::time::Duration::from_millis(180));
    let output_path = state.live_path.lock().ok().and_then(|p| p.clone());
    Ok(LiveLogStatus {
        active: false,
        output_path,
        lines: state.live_lines.load(Ordering::Relaxed),
        bytes: state.live_bytes.load(Ordering::Relaxed),
    })
}

fn main() {
    let temp_dir = std::env::temp_dir().join(format!("snipvr_iq_quest_{}", std::process::id()));
    let _ = fs::create_dir_all(&temp_dir);
    let cleanup_dir = temp_dir.clone();
    let live_child = Arc::new(Mutex::new(None));
    let live_active = Arc::new(AtomicBool::new(false));
    let cleanup_child = Arc::clone(&live_child);
    let cleanup_active = Arc::clone(&live_active);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            temp_dir,
            last_sessions: Mutex::new(Vec::new()),
            live_child,
            live_active,
            live_path: Mutex::new(None),
            live_lines: Arc::new(AtomicU64::new(0)),
            live_bytes: Arc::new(AtomicU64::new(0)),
        })
        .invoke_handler(tauri::generate_handler![
            get_default_export_dir,
            open_folder,
            cmd_open_qa_folder,
            open_url,
            cmd_check_update,
            cmd_download_and_install_update,
            expand_video_paths,
            cmd_analyze_video,
            cmd_get_frame_thumb,
            cmd_trim_video,
            cmd_compress_video_49mb,
            cmd_quest_status,
            cmd_list_quest_videos,
            cmd_pull_quest_videos_temp,
            cmd_enable_wireless_adb,
            cmd_disconnect_wireless_adb,
            cmd_list_quest_apps,
            cmd_quest_app_action,
            cmd_install_apk,
            cmd_install_packages,
            cmd_paths_have_installables,
            cmd_copy_latest_screenshot,
            cmd_qa_pull_todays_media,
            cmd_qa_scan_sessions,
            cmd_qa_clear_cache,
            cmd_qa_get_session_trim_info,
            cmd_qa_save_trimmed_session,
            cmd_qa_extract_repro_steps,
            cmd_qa_save_repro_steps,
            cmd_qa_save_session,
            cmd_qa_save_full_log,
            cmd_qa_start_live_log,
            cmd_qa_live_log_status,
            cmd_qa_stop_live_log
        ])
        .on_window_event(move |_window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                cleanup_active.store(false, Ordering::Relaxed);
                if let Ok(mut guard) = cleanup_child.lock() {
                    if let Some(mut child) = guard.take() {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                }
                // Shut down background adb.exe daemon so reinstalling/overwriting never hits a file lock
                let adb_bin = analyzer::find_binary(_window.app_handle(), "adb.exe");
                let mut kill_cmd = Command::new(&adb_bin);
                analyzer::hide_console(&mut kill_cmd);
                let _ = kill_cmd
                    .arg("kill-server")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .output();
                let _ = fs::remove_dir_all(&cleanup_dir);
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running SnipVR.IQ");
}
