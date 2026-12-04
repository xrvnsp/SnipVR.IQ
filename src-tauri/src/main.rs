#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adb;
mod analyzer;

use adb::{AppLogSession, LogScanResponse, QuestAppItem, QuestStatus, QuestVideoItem};
use analyzer::AnalysisResult;
use chrono::Local;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use tauri::{AppHandle, State};

struct AppState {
    temp_dir: PathBuf,
    last_sessions: Mutex<Vec<AppLogSession>>,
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

#[tauri::command]
fn open_folder(path: String) -> Result<(), String> {
    let _ = fs::create_dir_all(&path);
    #[cfg(windows)]
    {
        Command::new("explorer")
            .arg(&path)
            .spawn()
            .map_err(|e| format!("Failed to open folder: {e}"))?;
    }
    Ok(())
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
    let dest = PathBuf::from(export_dir).join("QA").join(today).join(sub);
    tauri::async_runtime::spawn_blocking(move || adb::pull_todays_quest_media(&app, remote, &exts, &dest))
        .await
        .map_err(|e| format!("Task join error: {e}"))?
}

#[tauri::command]
async fn cmd_qa_scan_sessions(
    app: AppHandle,
    state: State<'_, AppState>,
    include_system: bool,
) -> Result<LogScanResponse, String> {
    let (resp, raw) = tauri::async_runtime::spawn_blocking(move || {
        adb::scan_quest_app_sessions(&app, include_system)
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

#[tauri::command]
fn cmd_qa_save_session(
    state: State<'_, AppState>,
    session_index: usize,
    output_path: String,
) -> Result<usize, String> {
    let sessions = state.last_sessions.lock().map_err(|_| "Lock error")?;
    let s = sessions.get(session_index).ok_or("Invalid session index")?;
    if let Some(parent) = Path::new(&output_path).parent() {
        let _ = fs::create_dir_all(parent);
    }
    let header = format!(
        "# App: {} (PID {})\n# Session: {} -> {} ({})\n# Lines: {} | Errors: {}\n\n",
        s.package, s.pid, s.start_ts, s.end_ts, s.duration_str, s.line_count, s.error_count
    );
    fs::write(&output_path, header + &s.lines.join("\n"))
        .map_err(|e| format!("Failed to write log file: {e}"))?;
    Ok(s.line_count)
}

#[tauri::command]
fn cmd_qa_save_full_log(state: State<'_, AppState>, export_dir: String) -> Result<String, String> {
    let raw_file = state.temp_dir.join("last_raw_logcat.txt");
    if !raw_file.is_file() {
        return Err("No logcat buffer loaded yet. Open the QA tab or click 'Pull Last App Run Logs' first.".into());
    }
    let today = Local::now().format("%Y-%m-%d").to_string();
    let stamp = Local::now().format("%Y%m%d_%H%M%S").to_string();
    let dest_dir = PathBuf::from(export_dir).join("QA").join(today).join("Logs");
    let _ = fs::create_dir_all(&dest_dir);
    let out_path = dest_dir.join(format!("full_device_logcat_{}.txt", stamp));
    fs::copy(&raw_file, &out_path).map_err(|e| format!("Failed to save full log: {e}"))?;
    Ok(out_path.to_string_lossy().to_string())
}

fn main() {
    let temp_dir = std::env::temp_dir().join(format!("snipvr_iq_quest_{}", std::process::id()));
    let _ = fs::create_dir_all(&temp_dir);
    let cleanup_dir = temp_dir.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            temp_dir,
            last_sessions: Mutex::new(Vec::new()),
        })
        .invoke_handler(tauri::generate_handler![
            get_default_export_dir,
            open_folder,
            expand_video_paths,
            cmd_analyze_video,
            cmd_get_frame_thumb,
            cmd_trim_video,
            cmd_quest_status,
            cmd_list_quest_videos,
            cmd_pull_quest_videos_temp,
            cmd_enable_wireless_adb,
            cmd_disconnect_wireless_adb,
            cmd_list_quest_apps,
            cmd_quest_app_action,
            cmd_install_apk,
            cmd_copy_latest_screenshot,
            cmd_qa_pull_todays_media,
            cmd_qa_scan_sessions,
            cmd_qa_clear_cache,
            cmd_qa_save_session,
            cmd_qa_save_full_log
        ])
        .on_window_event(move |_window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                let _ = fs::remove_dir_all(&cleanup_dir);
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running SnipVR.IQ");
}
