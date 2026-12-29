#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adb;
mod analyzer;
mod repro;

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


#[tauri::command]
async fn cmd_qa_extract_repro_steps(
    app: AppHandle,
    state: State<'_, AppState>,
    session_index: usize,
) -> Result<repro::ReproReport, String> {
    let (pkg, pid, start_ts, end_ts, duration_str, lines) = {
        let sessions = state.last_sessions.lock().map_err(|_| "Lock error")?;
        let s = sessions
            .get(session_index)
            .ok_or("Invalid session index. Pull app logs first.")?;
        (
            s.package.clone(),
            s.pid.clone(),
            s.start_ts.clone(),
            s.end_ts.clone(),
            s.duration_str.clone(),
            s.lines.clone(),
        )
    };

    tauri::async_runtime::spawn_blocking(move || {
        let ref_year = Local::now().format("%Y").to_string().parse::<i32>().unwrap_or(2026);

        // Case A: Session came directly from an STCLogs file (logcat buffer already rolled over)
        if let Some(stc_fname) = pid.strip_prefix("STC:") {
            if let Ok(content) = adb::read_freeaura_stc_log(&app, stc_fname) {
                let parsed = repro::parse_stc_log_content(stc_fname, &content, ref_year);
                return Ok(repro::build_repro_report(
                    &pkg,
                    stc_fname,
                    &parsed.start_ts,
                    &parsed.end_ts,
                    &parsed.duration_str,
                    parsed.app_version,
                    &format!("STCLogs ({})", stc_fname),
                    parsed.events,
                ));
            }
        }

        // Case B: Parse logcat session lines (milestone mode if [QA_STEP] present, legacy heuristics otherwise)
        let force_milestone = pkg == repro::FREEAURA_PKG;
        let (mut events, _) = repro::parse_logcat_events(&lines, ref_year, force_milestone);
        let mut app_version: Option<String> = None;
        let mut source = "logcat".to_string();

        // For com.skillveri.FreeAura, also check matching STCLogs file on headset for App Version + any rolled-over milestones
        if pkg == repro::FREEAURA_PKG {
            let stc_files = adb::list_freeaura_stc_logs(&app);
            let sess_date_mmdd = start_ts.get(0..5).unwrap_or("");
            let sess_start_ms = repro::parse_logcat_ts(&format!("{}.000", start_ts), ref_year)
                .or_else(|| repro::parse_logcat_ts(&start_ts, ref_year))
                .map(|x| x.1);

            let mut best_stc: Option<(i64, repro::StcParsedFile)> = None;
            for fname in stc_files.into_iter().take(6) {
                if !sess_date_mmdd.is_empty() {
                    if let Some(fdate) = repro::parse_stc_filename_date(&fname) {
                        let f_mmdd = fdate.format("%m-%d").to_string();
                        let prev_mmdd = fdate.pred_opt().map(|d| d.format("%m-%d").to_string()).unwrap_or_default();
                        let next_mmdd = fdate.succ_opt().map(|d| d.format("%m-%d").to_string()).unwrap_or_default();
                        if f_mmdd != sess_date_mmdd && prev_mmdd != sess_date_mmdd && next_mmdd != sess_date_mmdd {
                            continue;
                        }
                    }
                }
                if let Ok(content) = adb::read_freeaura_stc_log(&app, &fname) {
                    let parsed = repro::parse_stc_log_content(&fname, &content, ref_year);
                    let diff = match (sess_start_ms, repro::parse_logcat_ts(&parsed.start_ts, ref_year).map(|x| x.1)) {
                        (Some(a), Some(b)) => (a - b).abs(),
                        _ => i64::MAX / 2,
                    };
                    if best_stc.as_ref().map(|(d, _)| diff < *d).unwrap_or(true) {
                        best_stc = Some((diff, parsed));
                    }
                }
            }

            if let Some((diff, parsed)) = best_stc {
                // Only merge if the STC file is reasonably close to this session (within 4 hours) or if logcat had 0 steps
                if diff <= 4 * 3_600_000 || events.is_empty() {
                    app_version = parsed.app_version;
                    if !parsed.events.is_empty() {
                        source = if events.is_empty() {
                            format!("STCLogs ({})", parsed.file_name)
                        } else {
                            format!("logcat + STCLogs ({})", parsed.file_name)
                        };
                        events.extend(parsed.events);
                    }
                }
            }
        }

        Ok(repro::build_repro_report(
            &pkg,
            &pid,
            &start_ts,
            &end_ts,
            &duration_str,
            app_version,
            &source,
            events,
        ))
    })
    .await
    .map_err(|e| format!("Task join error: {e}"))?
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

#[tauri::command]
fn cmd_copy_text(text: String) -> Result<(), String> {
    let mut cb = arboard::Clipboard::new().map_err(|e| format!("Clipboard error: {e}"))?;
    cb.set_text(text).map_err(|e| format!("Clipboard copy error: {e}"))?;
    Ok(())
}

#[cfg(target_os = "windows")]
mod single_instance {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    type Handle = *mut std::ffi::c_void;
    type Hwnd = *mut std::ffi::c_void;

    const ERROR_ALREADY_EXISTS: u32 = 183;
    const SW_RESTORE: i32 = 9;
    const MB_OK: u32 = 0x0000_0000;
    const MB_ICONINFORMATION: u32 = 0x0000_0040;
    const MB_TOPMOST: u32 = 0x0004_0000;
    const MB_SETFOREGROUND: u32 = 0x0001_0000;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(
            lp_mutex_attributes: *mut std::ffi::c_void,
            b_initial_owner: i32,
            lp_name: *const u16,
        ) -> Handle;
        fn GetLastError() -> u32;
        fn CloseHandle(h_object: Handle) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> Hwnd;
        fn ShowWindow(h_wnd: Hwnd, n_cmd_show: i32) -> i32;
        fn SetForegroundWindow(h_wnd: Hwnd) -> i32;
        fn MessageBoxW(
            h_wnd: Hwnd,
            lp_text: *const u16,
            lp_caption: *const u16,
            u_type: u32,
        ) -> i32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    pub struct InstanceGuard(Handle);

    impl Drop for InstanceGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    /// Acquire a per-user Windows named mutex. If another SnipVR.IQ is already open,
    /// focus the existing window, show a clear popup, and return None.
    pub fn acquire_or_notify() -> Option<InstanceGuard> {
        let mutex_name = to_wide("Local\\SnipVR_IQ_SingleInstance_Mutex_v1");
        unsafe {
            let handle = CreateMutexW(ptr::null_mut(), 1, mutex_name.as_ptr());
            if handle.is_null() {
                return Some(InstanceGuard(ptr::null_mut()));
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(handle);

                let win_title = to_wide("SnipVR.IQ");
                let hwnd = FindWindowW(ptr::null(), win_title.as_ptr());
                if !hwnd.is_null() {
                    ShowWindow(hwnd, SW_RESTORE);
                    SetForegroundWindow(hwnd);
                }

                let caption = to_wide("SnipVR.IQ Already Open");
                let body = to_wide(
                    "SnipVR.IQ is already running.\n\nSwitching you to the open window instead of opening a duplicate.",
                );
                MessageBoxW(
                    hwnd,
                    body.as_ptr(),
                    caption.as_ptr(),
                    MB_OK | MB_ICONINFORMATION | MB_TOPMOST | MB_SETFOREGROUND,
                );
                return None;
            }
            Some(InstanceGuard(handle))
        }
    }
}

fn main() {
    #[cfg(target_os = "windows")]
    let _instance_guard = match single_instance::acquire_or_notify() {
        Some(g) => g,
        None => return,
    };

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
            cmd_copy_text,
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
