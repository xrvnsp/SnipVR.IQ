use crate::analyzer::{find_binary, hide_console};
use arboard::{Clipboard, ImageData};
use chrono::Local;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tauri::AppHandle;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuestStatus {
    pub connected: bool,
    pub device_id: Option<String>,
    pub is_wireless: bool,
    pub battery_pct: Option<u8>,
    pub free_storage_gb: Option<f64>,
    pub latest_video: Option<String>,
    pub total_videos: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuestAppItem {
    pub package: String,
    pub is_running: bool,
    pub last_update_time: String,
    pub is_latest_installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuestVideoItem {
    pub name: String,
    pub size: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppLogSession {
    pub package: String,
    pub pid: String,
    pub start_ts: String,
    pub end_ts: String,
    pub duration_str: String,
    pub line_count: usize,
    pub error_count: usize,
    pub is_skillveri: bool,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogScanResponse {
    pub sessions: Vec<AppLogSession>,
    pub total_buffer_lines: usize,
}

fn run_adb(app: &AppHandle, args: &[&str]) -> Result<String, String> {
    let adb = find_binary(app, "adb.exe");
    let mut cmd = Command::new(&adb);
    hide_console(&mut cmd);
    let out = cmd
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("ADB failed ({}): {e}", adb.display()))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("ADB error: {}", err.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn run_adb_timeout(app: &AppHandle, args: &[&str], timeout_secs: u64) -> Result<String, String> {
    let adb = find_binary(app, "adb.exe");
    let mut cmd = Command::new(&adb);
    hide_console(&mut cmd);
    let mut child = cmd
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("ADB failed ({}): {e}", adb.display()))?;

    let mut stdout_pipe = child.stdout.take().ok_or("Failed to capture ADB stdout")?;
    let mut stderr_pipe = child.stderr.take().ok_or("Failed to capture ADB stderr")?;

    let out_handle = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        let _ = stdout_pipe.read_to_end(&mut buf);
        buf
    });
    let err_handle = std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut buf);
        buf
    });

    let start = std::time::Instant::now();
    let limit = std::time::Duration::from_secs(timeout_secs);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() >= limit {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "ADB timed out after {}s. Reconnect Quest USB/Wi-Fi and try again.",
                        timeout_secs
                    ));
                }
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
            Err(e) => return Err(format!("ADB wait error: {e}")),
        }
    };

    let out_bytes = out_handle.join().unwrap_or_default();
    let err_bytes = err_handle.join().unwrap_or_default();
    if !status.success() {
        let err = String::from_utf8_lossy(&err_bytes);
        return Err(format!("ADB error: {}", err.trim()));
    }
    Ok(String::from_utf8_lossy(&out_bytes).to_string())
}

pub fn ensure_quest_connected(app: &AppHandle) -> Result<String, String> {
    let out = run_adb(app, &["devices"])?;
    for line in out.lines().skip(1) {
        let l = line.trim();
        if l.ends_with("\tdevice") || l.contains(" device") {
            if let Some(id) = l.split_whitespace().next() {
                return Ok(id.to_string());
            }
        }
    }
    Err("No authorized Meta Quest detected over USB.\nConnect your Quest via USB and allow USB Debugging inside the headset.".into())
}

pub fn get_quest_status(app: &AppHandle) -> QuestStatus {
    let Ok(dev_id) = ensure_quest_connected(app) else {
        return QuestStatus {
            connected: false,
            device_id: None,
            is_wireless: false,
            battery_pct: None,
            free_storage_gb: None,
            latest_video: None,
            total_videos: 0,
        };
    };
    let is_wireless = dev_id.contains(':');

    // Battery %
    let batt_out = run_adb(app, &["shell", "dumpsys battery"]).unwrap_or_default();
    let re_batt = Regex::new(r"level:\s*(\d+)").unwrap();
    let battery_pct = re_batt
        .captures(&batt_out)
        .and_then(|c| c[1].parse::<u8>().ok());

    // Free storage in GB from df -k /sdcard
    let df_out = run_adb(app, &["shell", "df -k /sdcard"]).unwrap_or_default();
    let free_storage_gb = df_out.lines().nth(1).and_then(|line| {
        let cols: Vec<&str> = line.split_whitespace().collect();
        // Filesystem 1K-blocks Used Available Use% Mounted
        cols.get(3)
            .and_then(|s| s.parse::<f64>().ok())
            .map(|kb| ((kb / 1_048_576.0) * 10.0).round() / 10.0)
    });

    let ls = run_adb(app, &["shell", "ls -1t /sdcard/Oculus/VideoShots"]).unwrap_or_default();
    let mp4s: Vec<String> = ls
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| l.to_lowercase().ends_with(".mp4"))
        .collect();
    QuestStatus {
        connected: true,
        device_id: Some(dev_id),
        is_wireless,
        battery_pct,
        free_storage_gb,
        latest_video: mp4s.first().cloned(),
        total_videos: mp4s.len(),
    }
}

pub fn list_quest_videos(app: &AppHandle) -> Result<Vec<QuestVideoItem>, String> {
    ensure_quest_connected(app)?;
    let ls = run_adb(app, &["shell", "ls -lh -t /sdcard/Oculus/VideoShots"])?;
    let mut items = Vec::new();
    for line in ls.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if let Some(name) = parts.last() {
            if name.to_lowercase().ends_with(".mp4") {
                let sz = if parts.len() >= 5 { parts[4].to_string() } else { String::new() };
                items.push(QuestVideoItem {
                    name: (*name).to_string(),
                    size: sz,
                });
            }
        }
    }
    Ok(items)
}

pub fn pull_quest_files(app: &AppHandle, remote_dir: &str, filenames: &[String], dest_dir: &Path) -> Result<Vec<String>, String> {
    ensure_quest_connected(app)?;
    let _ = fs::create_dir_all(dest_dir);
    let mut pulled = Vec::new();
    for fname in filenames {
        let remote = format!("{}/{}", remote_dir, fname);
        let local = dest_dir.join(fname);
        let local_str = local.to_string_lossy().to_string();
        run_adb(app, &["pull", &remote, &local_str])?;
        if local.is_file() {
            pulled.push(local_str);
        }
    }
    Ok(pulled)
}

pub fn copy_latest_quest_screenshot(app: &AppHandle, temp_dir: &Path) -> Result<String, String> {
    ensure_quest_connected(app)?;
    let ls = run_adb(app, &["shell", "ls -1t /sdcard/Oculus/Screenshots"])?;
    let latest = ls
        .lines()
        .map(|l| l.trim().to_string())
        .find(|l| {
            let low = l.to_lowercase();
            low.ends_with(".jpg") || low.ends_with(".jpeg") || low.ends_with(".png")
        })
        .ok_or_else(|| "No screenshots found in /sdcard/Oculus/Screenshots.".to_string())?;

    let pulled = pull_quest_files(app, "/sdcard/Oculus/Screenshots", &[latest.clone()], temp_dir)?;
    let shot_path = pulled.first().ok_or("Failed to pull screenshot.")?;

    let img = image::open(shot_path)
        .map_err(|e| format!("Could not decode screenshot: {e}"))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let img_data = ImageData {
        width: w as usize,
        height: h as usize,
        bytes: Cow::Owned(img.into_raw()),
    };
    let mut cb = Clipboard::new().map_err(|e| format!("Clipboard unavailable: {e}"))?;
    cb.set_image(img_data).map_err(|e| format!("Failed to copy image to clipboard: {e}"))?;
    Ok(latest)
}

pub fn pull_todays_quest_media(
    app: &AppHandle,
    remote_dir: &str,
    exts: &[&str],
    dest_dir: &Path,
) -> Result<Vec<String>, String> {
    ensure_quest_connected(app)?;
    let today_iso = Local::now().format("%Y-%m-%d").to_string();
    let today_compact = Local::now().format("%Y%m%d").to_string();

    let stat_cmd = format!(
        "for f in {}/*; do [ -f \"$f\" ] && stat -c '%y|%n' \"$f\"; done",
        remote_dir
    );
    let raw = run_adb(app, &["shell", &stat_cmd]).unwrap_or_default();
    let mut matched: Vec<String> = Vec::new();
    for line in raw.lines() {
        if let Some((dt, full)) = line.split_once('|') {
            let fname = Path::new(full.trim())
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let low = fname.to_lowercase();
            if exts.iter().any(|e| low.ends_with(e))
                && (dt.trim().starts_with(&today_iso) || fname.contains(&today_compact))
            {
                matched.push(fname);
            }
        }
    }
    if matched.is_empty() {
        return Ok(Vec::new());
    }
    pull_quest_files(app, remote_dir, &matched, dest_dir)
}

fn parse_ts_sec(line: &str) -> Option<(String, f64)> {
    // Fast zero-regex parser for threadtime format: "MM-DD HH:MM:SS.mmm ..."
    let b = line.as_bytes();
    if b.len() < 18 {
        return None;
    }
    if b[2] != b'-' || b[5] != b' ' || b[8] != b':' || b[11] != b':' || b[14] != b'.' {
        return None;
    }
    let hh = line.get(6..8)?.parse::<f64>().ok()?;
    let mm = line.get(9..11)?.parse::<f64>().ok()?;
    let ss = line.get(12..14)?.parse::<f64>().ok()?;
    let ms = line.get(15..18)?.parse::<f64>().ok()?;
    let ts = line.get(0..14)?.to_string();
    Some((ts, hh * 3600.0 + mm * 60.0 + ss + ms / 1000.0))
}

fn line_pid_and_level(line: &str) -> (&str, &str) {
    let mut ws = line.split_whitespace();
    let _d = ws.next();
    let _t = ws.next();
    let pid = ws.next().unwrap_or("");
    let _tid = ws.next();
    let level = ws.next().unwrap_or("");
    (pid, level)
}

fn fmt_hms(sec: f64) -> String {
    let total = sec.max(0.0).round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{}h {:02}m {:02}s", h, m, s)
    } else if m > 0 {
        format!("{}m {:02}s", m, s)
    } else {
        format!("{}s", s)
    }
}


pub fn list_freeaura_stc_logs(app: &AppHandle) -> Vec<String> {
    let Ok(dev_id) = ensure_quest_connected(app) else {
        return Vec::new();
    };
    let out = run_adb_timeout(
        app,
        &["-s", &dev_id, "shell", "ls", "-1", crate::repro::FREEAURA_STC_DIR],
        6,
    )
    .unwrap_or_default();
    let mut files: Vec<String> = out
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| l.starts_with("STCClient_") && l.ends_with(".log"))
        .collect();
    // Lexicographical descending order = newest YYYY-MM-DD_HH-mm-ss first
    files.sort_by(|a, b| b.cmp(a));
    files
}

pub fn read_freeaura_stc_log(app: &AppHandle, file_name: &str) -> Result<String, String> {
    let dev_id = ensure_quest_connected(app)?;
    let remote = format!("{}/{}", crate::repro::FREEAURA_STC_DIR, file_name);
    run_adb_timeout(app, &["-s", &dev_id, "shell", "cat", &remote], 15)
}

pub fn scan_quest_app_sessions(app: &AppHandle, include_system: bool, couple_sessions: bool) -> Result<(LogScanResponse, Vec<String>), String> {
    let dev_id = ensure_quest_connected(app)?;
    let raw = run_adb_timeout(
        app,
        &["-s", &dev_id, "logcat", "-d", "-b", "main", "-b", "system", "-b", "crash", "-v", "threadtime"],
        25,
    )?;
    // Best-effort bump ring buffer to 16M for future runs
    let _ = run_adb_timeout(app, &["-s", &dev_id, "logcat", "-G", "16M"], 5);

    let all_lines: Vec<String> = raw.lines().map(|l| l.to_string()).collect();
    let skip_prefixes = [
        "com.oculus.",
        "com.meta.",
        "com.android.",
        "android.",
        "com.google.",
        "com.qualcomm.",
        "com.facebook.",
        "com.horizon.",
    ];
    let is_allowed = |pkg: &str| include_system || !skip_prefixes.iter().any(|p| pkg.starts_with(p));

    let pat_start = Regex::new(r"Start proc\s+(\d+):([A-Za-z0-9_\.]+)/").unwrap();
    let pat_focus = Regex::new(r"pid:\s*(\d+).*?rootActivityPkg:\s*([A-Za-z0-9_\.]+)").unwrap();
    let pat_kill = Regex::new(r"(?:Killing|Got obituary of|Force stopping)\s+(?:(\d+):)?([A-Za-z0-9_\.]+)").unwrap();
    let pat_gone = Regex::new(r"onActivitiesGone:.*?for\s+([A-Za-z0-9_\.]+)").unwrap();

    struct Span {
        pkg: String,
        pid: String,
        start_idx: usize,
        end_idx: usize,
        start_ts: String,
        end_ts: String,
        start_sec: f64,
        end_sec: f64,
    }

    let mut spans: Vec<Span> = Vec::new();
    let mut active: Option<Span> = None;

    for (idx, ln) in all_lines.iter().enumerate() {
        let (ts_str, ts_sec) = parse_ts_sec(ln).unwrap_or_else(|| (String::new(), -1.0));

        if ln.contains("Start proc") {
        if let Some(c) = pat_start.captures(ln) {
            let pid_c = c[1].to_string();
            let pkg_c = c[2].to_string();
            if is_allowed(&pkg_c) {
                if let Some(mut prev) = active.take() {
                    prev.end_idx = prev.end_idx.max(idx.saturating_sub(1));
                    spans.push(prev);
                }
                active = Some(Span {
                    pkg: pkg_c,
                    pid: pid_c,
                    start_idx: idx,
                    end_idx: idx,
                    start_ts: ts_str.clone(),
                    end_ts: ts_str,
                    start_sec: ts_sec,
                    end_sec: ts_sec,
                });
                continue;
            }
        }
        }

        if ln.contains("rootActivityPkg:") {
        if let Some(c) = pat_focus.captures(ln) {
            let pid_c = c[1].to_string();
            let pkg_c = c[2].to_string();
            if is_allowed(&pkg_c) {
                let need_new = match &active {
                    None => true,
                    Some(a) => {
                        a.pkg != pkg_c
                            || a.pid != pid_c
                            || (ts_sec >= 0.0 && a.end_sec >= 0.0 && (ts_sec - a.end_sec) > 180.0)
                    }
                };
                if need_new {
                    if let Some(prev) = active.take() {
                        spans.push(prev);
                    }
                    active = Some(Span {
                        pkg: pkg_c,
                        pid: pid_c,
                        start_idx: idx,
                        end_idx: idx,
                        start_ts: ts_str.clone(),
                        end_ts: ts_str,
                        start_sec: ts_sec,
                        end_sec: ts_sec,
                    });
                } else if let Some(a) = active.as_mut() {
                    a.end_idx = idx;
                    if !ts_str.is_empty() {
                        a.end_ts = ts_str;
                        a.end_sec = ts_sec;
                    }
                }
                continue;
            }
        }
        }

        if let Some(a) = active.as_mut() {
            let (line_pid, _) = line_pid_and_level(ln);
            if line_pid == a.pid || ln.contains(&a.pkg) {
                let is_resume = ln.contains("setVisibility=true")
                    || ln.contains("resumeTopActivity")
                    || ln.contains("onImmersiveActivityAppeared");
                if is_resume && ts_sec >= 0.0 && a.end_sec >= 0.0 && (ts_sec - a.end_sec) > 300.0 {
                    let finished = active.take().unwrap();
                    let (pkg_c, pid_c) = (finished.pkg.clone(), finished.pid.clone());
                    spans.push(finished);
                    active = Some(Span {
                        pkg: pkg_c,
                        pid: pid_c,
                        start_idx: idx,
                        end_idx: idx,
                        start_ts: ts_str.clone(),
                        end_ts: ts_str,
                        start_sec: ts_sec,
                        end_sec: ts_sec,
                    });
                    continue;
                } else {
                    a.end_idx = idx;
                    if !ts_str.is_empty() {
                        a.end_ts = ts_str.clone();
                        a.end_sec = ts_sec;
                    }
                }
            }

            let killed = ((ln.contains("Killing") || ln.contains("Got obituary of") || ln.contains("Force stopping"))
                && pat_kill
                    .captures(ln)
                    .map(|c| c[2].eq(&a.pkg))
                    .unwrap_or(false))
                || (ln.contains("onActivitiesGone:")
                    && pat_gone
                        .captures(ln)
                        .map(|c| c[1].eq(&a.pkg))
                        .unwrap_or(false));
            if killed {
                a.end_idx = idx;
                if !ts_str.is_empty() {
                    a.end_ts = ts_str;
                    a.end_sec = ts_sec;
                }
                spans.push(active.take().unwrap());
            }
        }
    }
    if let Some(a) = active {
        spans.push(a);
    }

    let sys_tags = [
        "Unity",
        "AndroidRuntime",
        "DEBUG",
        "ActivityManager",
        "ActivityTaskManager",
        "VolumetricContentMonitor",
        "WindowManager",
        "lmkd",
        "Thermal",
        "FATAL EXCEPTION",
        "Fatal signal",
        "ANR in ",
    ];

    // Couple all spans for the same app package (per date MM-DD) into ONE continuous session from first start to final end
    struct CoupledSpan {
        pkg: String,
        pids: Vec<String>,
        start_idx: usize,
        end_idx: usize,
        start_ts: String,
        end_ts: String,
        start_sec: f64,
        end_sec: f64,
    }

    let mut coupled: Vec<CoupledSpan> = Vec::new();

    if couple_sessions {
        let mut coupled_map: HashMap<(String, String), usize> = HashMap::new();
        for s in spans {
            let date_key = if s.start_ts.len() >= 5 {
                s.start_ts[..5].to_string()
            } else if s.end_ts.len() >= 5 {
                s.end_ts[..5].to_string()
            } else {
                "Unknown".to_string()
            };
            let key = (s.pkg.clone(), date_key);
            if let Some(&ci) = coupled_map.get(&key) {
                let c = &mut coupled[ci];
                if !s.pid.is_empty() && !c.pids.iter().any(|p| p == &s.pid) {
                    c.pids.push(s.pid);
                }
                if s.start_idx < c.start_idx {
                    c.start_idx = s.start_idx;
                    if !s.start_ts.is_empty() {
                        c.start_ts = s.start_ts;
                        c.start_sec = s.start_sec;
                    }
                }
                if s.end_idx >= c.end_idx {
                    c.end_idx = s.end_idx;
                    if !s.end_ts.is_empty() {
                        c.end_ts = s.end_ts;
                        c.end_sec = s.end_sec;
                    }
                }
            } else {
                let ci = coupled.len();
                let pids = if s.pid.is_empty() { Vec::new() } else { vec![s.pid] };
                coupled.push(CoupledSpan {
                    pkg: s.pkg,
                    pids,
                    start_idx: s.start_idx,
                    end_idx: s.end_idx,
                    start_ts: s.start_ts,
                    end_ts: s.end_ts,
                    start_sec: s.start_sec,
                    end_sec: s.end_sec,
                });
                coupled_map.insert(key, ci);
            }
        }
    } else {
        // Session-wise mode: keep each separate run (e.g. 1-2 PM and 4-5 PM) as its own row
        for s in spans {
            let pids = if s.pid.is_empty() { Vec::new() } else { vec![s.pid] };
            coupled.push(CoupledSpan {
                pkg: s.pkg,
                pids,
                start_idx: s.start_idx,
                end_idx: s.end_idx,
                start_ts: s.start_ts,
                end_ts: s.end_ts,
                start_sec: s.start_sec,
                end_sec: s.end_sec,
            });
        }
    }

    // Sort newest-ended coupled app sessions first
    coupled.sort_by(|a, b| b.end_idx.cmp(&a.end_idx));

    let mut sessions: Vec<AppLogSession> = Vec::new();
    for s in coupled {
        let lo = s.start_idx.saturating_sub(1);
        let hi = (s.end_idx + 1).min(all_lines.len().saturating_sub(1));
        let pkg_low = s.pkg.to_lowercase();
        let mut lines_out = Vec::new();
        let mut err_cnt = 0usize;

        for ln in &all_lines[lo..=hi] {
            if ln.contains("MessageExecutionMonitor") {
                continue;
            }
            let (line_pid, level) = line_pid_and_level(ln);
            let pid_match = !line_pid.is_empty() && s.pids.iter().any(|p| p == line_pid);
            if pid_match || ln.contains(&s.pkg) || sys_tags.iter().any(|t| ln.contains(t)) {
                lines_out.push(ln.clone());
                if level == "E" || level == "F" || ln.contains("FATAL") || ln.contains("Exception") {
                    err_cnt += 1;
                }
            }
        }
        let mut dur = if s.start_sec >= 0.0 && s.end_sec >= 0.0 {
            s.end_sec - s.start_sec
        } else {
            0.0
        };
        if dur < 0.0 {
            dur += 86400.0;
        }
        let pid_label = if s.pids.is_empty() {
            "—".to_string()
        } else if s.pids.len() == 1 {
            s.pids[0].clone()
        } else {
            format!("{} (+{})", s.pids[0], s.pids.len() - 1)
        };
        sessions.push(AppLogSession {
            package: s.pkg,
            pid: pid_label,
            start_ts: if s.start_ts.is_empty() { "Unknown".into() } else { s.start_ts },
            end_ts: if s.end_ts.is_empty() { "Unknown".into() } else { s.end_ts },
            duration_str: fmt_hms(dur),
            line_count: lines_out.len(),
            error_count: err_cnt,
            is_skillveri: pkg_low.contains("skillveri"),
            lines: lines_out,
        });
    }

    // Fallback: include recent FreeAura STCLogs files on headset that are no longer in logcat buffer
    let stc_files = list_freeaura_stc_logs(app);
    if !stc_files.is_empty() {
        let ref_year = Local::now().format("%Y").to_string().parse::<i32>().unwrap_or(2026);
        let existing_freeaura_ms: Vec<i64> = sessions
            .iter()
            .filter(|s| s.package == crate::repro::FREEAURA_PKG)
            .filter_map(|s| crate::repro::parse_logcat_ts(&format!("{}.000", s.start_ts), ref_year).map(|x| x.1))
            .collect();

        for fname in stc_files.into_iter().take(5) {
            if let Ok(content) = read_freeaura_stc_log(app, &fname) {
                let parsed = crate::repro::parse_stc_log_content(&fname, &content, ref_year);
                if parsed.filtered_lines.is_empty() {
                    continue;
                }
                let stc_start_ms = crate::repro::parse_logcat_ts(&parsed.start_ts, ref_year).map(|x| x.1);
                let covered_by_logcat = match stc_start_ms {
                    Some(sms) => existing_freeaura_ms.iter().any(|&lms| (lms - sms).abs() <= 300_000),
                    None => false,
                };
                if !covered_by_logcat {
                    sessions.push(AppLogSession {
                        package: crate::repro::FREEAURA_PKG.to_string(),
                        pid: format!("STC:{}", fname),
                        start_ts: parsed.start_ts,
                        end_ts: parsed.end_ts,
                        duration_str: parsed.duration_str,
                        line_count: parsed.filtered_lines.len(),
                        error_count: parsed.error_count,
                        is_skillveri: true,
                        lines: parsed.filtered_lines,
                    });
                }
            }
        }
    }

    let total_buffer_lines = all_lines.len();
    Ok((
        LogScanResponse {
            sessions,
            total_buffer_lines,
        },
        all_lines,
    ))
}


fn get_package_update_times(app: &AppHandle) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let out = run_adb(app, &["shell", "dumpsys", "package", "packages"]).unwrap_or_default();
    let mut current_pkg: Option<String> = None;
    for raw in out.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("Package [") {
            if let Some(end_idx) = rest.find(']') {
                current_pkg = Some(rest[..end_idx].trim().to_string());
                continue;
            }
        }
        if let Some(ref pkg) = current_pkg {
            if let Some(ts) = line.strip_prefix("lastUpdateTime=") {
                let ts_clean = ts.trim().to_string();
                if !ts_clean.is_empty() {
                    map.insert(pkg.clone(), ts_clean);
                }
            }
        }
    }
    map
}

pub fn install_apk_to_quest(app: &AppHandle, apk_path: &str) -> Result<String, String> {
    ensure_quest_connected(app)?;
    let p = Path::new(apk_path);
    if !p.is_file() {
        return Err(format!("APK file not found: {}", apk_path));
    }
    let fname = p
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| apk_path.to_string());
    // -r = replace existing app (keep data), -d = allow version downgrade for QA builds
    let out = run_adb(app, &["install", "-r", "-d", apk_path])?;
    if out.contains("Success") {
        // Auto-launch the newly installed/updated package
        if let Ok(apps) = list_quest_apps(app, "") {
            if let Some(latest) = apps.first() {
                match quest_app_action(app, &latest.package, "launch") {
                    Ok(_) => {
                        return Ok(format!(
                            "Installed {} & auto-launched {} on Meta Quest!",
                            fname, latest.package
                        ));
                    }
                    Err(e) => {
                        return Ok(format!(
                            "Installed {} on Meta Quest! (Auto-launch skipped: {})",
                            fname, e
                        ));
                    }
                }
            }
        }
        Ok(format!("Installed {} on Meta Quest!", fname))
    } else {
        Ok(format!("{} -> {}", fname, out.trim()))
    }
}


fn extract_obb_package(obb_path: &Path) -> Option<String> {
    let fname = obb_path.file_name()?.to_string_lossy().to_string();
    // Standard Android/Meta Quest OBB naming: main.<ver>.<package>.obb or patch.<ver>.<package>.obb
    let re = Regex::new(r"^(?:main|patch)\.\d+\.([A-Za-z0-9_\.]+)\.obb$").ok()?;
    if let Some(c) = re.captures(&fname) {
        return Some(c[1].to_string());
    }
    // Fallback: if parent directory looks like a Java/Android package name (e.g. com.company.app)
    if let Some(parent) = obb_path.parent().and_then(|p| p.file_name()) {
        let pname = parent.to_string_lossy().to_string();
        if pname.contains('.') && pname.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_') {
            return Some(pname);
        }
    }
    None
}

fn collect_apk_and_obb_files(paths: &[String]) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut apks: Vec<PathBuf> = Vec::new();
    let mut obbs: Vec<PathBuf> = Vec::new();

    fn visit_dir(dir: &Path, depth: u8, apks: &mut Vec<PathBuf>, obbs: &mut Vec<PathBuf>) {
        let mut stack = vec![(dir.to_path_buf(), depth)];
        while let Some((cur, d)) = stack.pop() {
            if let Ok(entries) = fs::read_dir(&cur) {
                for entry in entries.flatten() {
                    let fp = entry.path();
                    if fp.is_file() {
                        match fp.extension().and_then(|s| s.to_str()).map(|s| s.to_lowercase()).as_deref() {
                            Some("apk") => apks.push(fp),
                            Some("obb") => obbs.push(fp),
                            _ => {}
                        }
                    } else if fp.is_dir() && d > 0 {
                        stack.push((fp, d - 1));
                    }
                }
            }
        }
    }

    for raw in paths {
        let p = PathBuf::from(raw);
        if p.is_dir() {
            visit_dir(&p, 2, &mut apks, &mut obbs);
        } else if p.is_file() {
            match p.extension().and_then(|s| s.to_str()).map(|s| s.to_lowercase()).as_deref() {
                Some("apk") => apks.push(p),
                Some("obb") => obbs.push(p),
                _ => {}
            }
        }
    }

    apks.sort();
    apks.dedup();
    obbs.sort();
    obbs.dedup();
    (apks, obbs)
}

pub fn install_packages_to_quest(app: &AppHandle, input_paths: &[String]) -> Result<String, String> {
    let dev_id = ensure_quest_connected(app)?;
    let (apks, mut obbs) = collect_apk_and_obb_files(input_paths);

    if apks.is_empty() && obbs.is_empty() {
        return Err("No .apk or .obb files found in the selected path(s).".into());
    }

    let mut summary: Vec<String> = Vec::new();
    let mut last_installed_pkg: Option<String> = None;

    // 1. Install all APKs first (without launching yet so OBBs can be pushed before launch)
    for apk in &apks {
        let apk_str = apk.to_string_lossy().to_string();
        let fname = apk
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| apk_str.clone());
        let out = run_adb(app, &["-s", &dev_id, "install", "-r", "-d", &apk_str])?;
        if out.contains("Success") {
            summary.push(format!("✓ APK installed: {}", fname));
            if let Ok(apps) = list_quest_apps(app, "") {
                if let Some(latest) = apps.first() {
                    last_installed_pkg = Some(latest.package.clone());
                }
            }
        } else {
            summary.push(format!("• APK {}: {}", fname, out.trim()));
        }
    }

    // 2. If user only selected/dropped an .apk, auto-detect companion .obb files in the same folder
    //    Supports both Android-named (main.<ver>.<pkg>.obb) AND Unity Split Application Binary (<AppName>.main.obb / <AppName>.patch.obb)
    if !apks.is_empty() && obbs.is_empty() {
        for apk in &apks {
            let apk_stem = apk
                .file_stem()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if let Some(parent) = apk.parent() {
                if let Ok(entries) = fs::read_dir(parent) {
                    for entry in entries.flatten() {
                        let fp = entry.path();
                        if fp.is_file()
                            && fp.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("obb")).unwrap_or(false)
                        {
                            let obb_low = fp.file_name().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
                            let pkg_match = last_installed_pkg
                                .as_deref()
                                .map(|pkg| extract_obb_package(&fp).as_deref() == Some(pkg))
                                .unwrap_or(false);
                            let unity_match = !apk_stem.is_empty()
                                && (obb_low == format!("{}.main.obb", apk_stem)
                                    || obb_low == format!("{}.patch.obb", apk_stem)
                                    || obb_low == format!("{}.obb", apk_stem));
                            if pkg_match || unity_match {
                                obbs.push(fp);
                            }
                        }
                    }
                }
                if let Some(ref pkg) = last_installed_pkg {
                    let pkg_sub = parent.join(pkg);
                    if pkg_sub.is_dir() {
                        if let Ok(entries) = fs::read_dir(&pkg_sub) {
                            for entry in entries.flatten() {
                                let fp = entry.path();
                                if fp.is_file()
                                    && fp.extension().and_then(|s| s.to_str()).map(|s| s.eq_ignore_ascii_case("obb")).unwrap_or(false)
                                {
                                    obbs.push(fp);
                                }
                            }
                        }
                    }
                }
            }
        }
        obbs.sort();
        obbs.dedup();
    }

    // Helper: read installed package's exact Android versionCode from Quest so Unity *.main.obb gets renamed to main.<versionCode>.<pkg>.obb
    let get_pkg_version_code = |pkg: &str| -> String {
        let dump = run_adb(app, &["-s", &dev_id, "shell", "dumpsys", "package", pkg]).unwrap_or_default();
        let re_vc = Regex::new(r"versionCode=(\d+)").unwrap();
        re_vc
            .captures(&dump)
            .map(|c| c[1].to_string())
            .unwrap_or_else(|| "1".to_string())
    };
    let re_std_obb = Regex::new(r"^(?:main|patch)\.\d+\.[A-Za-z0-9_\.]+\.obb$").unwrap();

    // 3. Push all OBB expansion files into /sdcard/Android/obb/<package>/ using Android's required filename
    let mut pushed_obb_pkg: Option<String> = None;
    let mut cleaned_obb_dirs: std::collections::HashSet<String> = std::collections::HashSet::new();
    for obb in &obbs {
        let obb_str = obb.to_string_lossy().to_string();
        let fname = obb
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| obb_str.clone());
        let pkg = extract_obb_package(obb)
            .or_else(|| last_installed_pkg.clone())
            .ok_or_else(|| {
                format!(
                    "Could not detect package name for {}. Drop it together with its .apk (or name it main.<ver>.<package>.obb).",
                    fname
                )
            })?;

        let remote_name = if re_std_obb.is_match(&fname) {
            fname.clone()
        } else {
            // Unity Split Application Binary outputs "<AppName>.main.obb" / "<AppName>.patch.obb".
            // Android ONLY reads it if named "main.<versionCode>.<package>.obb" (or "patch.<versionCode>.<package>.obb").
            let kind = if fname.to_lowercase().ends_with(".patch.obb") {
                "patch"
            } else {
                "main"
            };
            let ver_code = get_pkg_version_code(&pkg);
            format!("{}.{}.{}.obb", kind, ver_code, pkg)
        };

        let remote_dir = format!("/sdcard/Android/obb/{}", pkg);
        let remote_file = format!("{}/{}", remote_dir, remote_name);
        let _ = run_adb(app, &["-s", &dev_id, "shell", "mkdir", "-p", &remote_dir])?;
        // Remove stale OBBs once per package before pushing fresh main/patch OBB(s)
        if cleaned_obb_dirs.insert(remote_dir.clone()) {
            let _ = run_adb(app, &["-s", &dev_id, "shell", &format!("rm -f {}/*.obb", remote_dir)]);
        }
        run_adb(app, &["-s", &dev_id, "push", &obb_str, &remote_file])?;
        pushed_obb_pkg = Some(pkg.clone());
        if remote_name != fname {
            summary.push(format!("✓ OBB pushed & renamed: {} -> {}/{}", fname, remote_dir, remote_name));
        } else {
            summary.push(format!("✓ OBB pushed: {} -> {}", fname, remote_dir));
        }
    }

    // 4. Auto-launch the installed app AFTER all OBB files are in place
    if !apks.is_empty() {
        let launch_pkg = last_installed_pkg.or(pushed_obb_pkg);
        if let Some(pkg) = launch_pkg {
            match quest_app_action(app, &pkg, "launch") {
                Ok(_) => summary.push(format!("▶ Auto-launched {} on Meta Quest!", pkg)),
                Err(e) => summary.push(format!("(Auto-launch skipped: {})", e)),
            }
        }
    }

    Ok(summary.join("\n"))
}

pub fn enable_wireless_adb(app: &AppHandle) -> Result<String, String> {
    ensure_quest_connected(app)?;
    let ip_out = run_adb(app, &["shell", "ip -f inet addr show wlan0"])?;
    let re_ip = Regex::new(r"inet\s+(\d+\.\d+\.\d+\.\d+)").unwrap();
    let ip = re_ip
        .captures(&ip_out)
        .map(|c| c[1].to_string())
        .ok_or_else(|| "Could not detect Quest Wi-Fi IP. Make sure Quest is connected to the same Wi-Fi network.".to_string())?;

    let _ = run_adb(app, &["tcpip", "5555"])?;
    std::thread::sleep(std::time::Duration::from_millis(1200));
    let target = format!("{}:5555", ip);
    let conn = run_adb(app, &["connect", &target])?;
    Ok(format!("Wireless ADB enabled at {} ({}). You can now unplug the USB cable!", target, conn.trim()))
}

pub fn disconnect_wireless_adb(app: &AppHandle) -> Result<String, String> {
    let out = run_adb(app, &["disconnect"])?;
    Ok(out.trim().to_string())
}

pub fn list_quest_apps(app: &AppHandle, filter_prefix: &str) -> Result<Vec<QuestAppItem>, String> {
    ensure_quest_connected(app)?;
    let out = run_adb(app, &["shell", "pm list packages -3"])?;
    let pkgs: Vec<String> = out
        .lines()
        .filter_map(|l| l.trim().strip_prefix("package:"))
        .map(|s| s.trim().to_string())
        .filter(|p| {
            if filter_prefix.is_empty() {
                true
            } else {
                p.to_lowercase().contains(&filter_prefix.to_lowercase())
            }
        })
        .collect();

    let update_times = get_package_update_times(app);
    let ps_out = run_adb(app, &["shell", "ps -A -o NAME"]).unwrap_or_default();

    let mut items: Vec<QuestAppItem> = pkgs
        .into_iter()
        .map(|pkg| {
            let running = ps_out.lines().any(|l| l.trim() == pkg);
            let ts = update_times.get(&pkg).cloned().unwrap_or_default();
            QuestAppItem {
                package: pkg,
                is_running: running,
                last_update_time: ts,
                is_latest_installed: false,
            }
        })
        .collect();

    // Sort by latest installed/updated descending, then package name ascending
    items.sort_by(|a, b| {
        b.last_update_time
            .cmp(&a.last_update_time)
            .then_with(|| a.package.cmp(&b.package))
    });

    if let Some(first) = items.first_mut() {
        if !first.last_update_time.is_empty() {
            first.is_latest_installed = true;
        }
    }
    Ok(items)
}

pub fn quest_app_action(app: &AppHandle, package: &str, action: &str) -> Result<String, String> {
    ensure_quest_connected(app)?;
    match action {
        "launch" => {
            let out = run_adb(app, &["shell", "monkey", "-p", package, "-c", "android.intent.category.LAUNCHER", "1"]);
            match out {
                Ok(txt) if !txt.contains("No activities found") => {
                    Ok(format!("Launched {} ({})", package, txt.lines().last().unwrap_or("OK").trim()))
                }
                _ => {
                    let fb = run_adb(app, &["shell", "monkey", "-p", package, "1"])?;
                    Ok(format!("Launched {} ({})", package, fb.lines().last().unwrap_or("OK").trim()))
                }
            }
        }
        "force-stop" => {
            let _ = run_adb(app, &["shell", "am", "force-stop", package])?;
            Ok(format!("Force-stopped {}", package))
        }
        "clear-data" => {
            let out = run_adb(app, &["shell", "pm", "clear", package])?;
            Ok(format!("Cleared data for {} ({})", package, out.trim()))
        }
        "uninstall" => {
            let out = run_adb(app, &["uninstall", package])?;
            Ok(format!("Uninstalled {} ({})", package, out.trim()))
        }
        _ => Err(format!("Unknown action: {}", action)),
    }
}
