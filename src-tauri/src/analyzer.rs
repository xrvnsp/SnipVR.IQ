use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tauri::{AppHandle, Emitter, Manager};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

pub fn hide_console(cmd: &mut Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisResult {
    pub video_path: String,
    pub file_name: String,
    pub duration: f64,
    pub start_time: f64,
    pub end_time: f64,
    pub kept_duration: f64,
    pub trimmed_duration: f64,
    pub has_metrics_overlay: bool,
    pub has_audio_issue: bool,
    pub audio_status: String,
    pub mean_volume_db: Option<f64>,
    pub start_thumb_b64: String,
    pub end_thumb_b64: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProgressEvent {
    pub kind: String, // "analyze" or "export"
    pub label: String,
    pub percent: f64,
}

pub fn find_binary(app: &AppHandle, exe_name: &str) -> PathBuf {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(res_dir) = app.path().resource_dir() {
        candidates.push(res_dir.join("binaries").join(exe_name));
        candidates.push(res_dir.join(exe_name));
    }
    if let Ok(cur_exe) = std::env::current_exe() {
        if let Some(dir) = cur_exe.parent() {
            candidates.push(dir.join("binaries").join(exe_name));
            candidates.push(dir.join(exe_name));
        }
    }
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        candidates.push(PathBuf::from(&local_app).join("SnipVR.IQ").join("platform_tools").join(exe_name));
    }
    if exe_name.starts_with("adb") {
        candidates.push(PathBuf::from(r"C:\Program Files\Meta VR Developer Hub\resources\bin\adb.exe"));
        candidates.push(PathBuf::from(r"C:\Program Files\Meta Quest Developer Hub\resources\bin\adb.exe"));
        candidates.push(PathBuf::from(r"C:\platform-tools\adb.exe"));
    }
    for c in candidates {
        if c.is_file() {
            return c;
        }
    }
    PathBuf::from(exe_name)
}

pub fn probe_duration_and_dims(ffmpeg: &Path, video_path: &str) -> Result<(f64, u32, u32), String> {
    let mut cmd = Command::new(ffmpeg);
    hide_console(&mut cmd);
    let out = cmd
        .args(["-i", video_path])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("Failed to run ffmpeg: {e}"))?;

    let stderr = String::from_utf8_lossy(&out.stderr);
    let re_dur = Regex::new(r"Duration:\s*(\d{2}):(\d{2}):(\d{2}\.\d+)").unwrap();
    let duration = re_dur
        .captures(&stderr)
        .map(|c| {
            let h: f64 = c[1].parse().unwrap_or(0.0);
            let m: f64 = c[2].parse().unwrap_or(0.0);
            let s: f64 = c[3].parse().unwrap_or(0.0);
            h * 3600.0 + m * 60.0 + s
        })
        .unwrap_or(0.0);

    let re_dim = Regex::new(r"Video:.*?,\s*(\d{2,5})x(\d{2,5})").unwrap();
    let (w, h) = re_dim
        .captures(&stderr)
        .map(|c| (c[1].parse().unwrap_or(1024), c[2].parse().unwrap_or(1024)))
        .unwrap_or((1024, 1024));

    if duration <= 0.0 {
        return Err("Could not determine video duration via FFmpeg.".into());
    }
    Ok((duration, w, h))
}

fn has_ovr_metrics_hud_rgb(rgb: &[u8], w: usize, h: usize) -> bool {
    let y1 = ((h as f64) * 0.16).max(1.0) as usize;
    let x0 = ((w as f64) * 0.30) as usize;
    let x1 = ((w as f64) * 0.72) as usize;
    let mut green_cnt: usize = 0;
    let mut total: usize = 0;
    for y in 0..y1.min(h) {
        for x in x0..x1.min(w) {
            let idx = (y * w + x) * 3;
            let r = rgb[idx] as i16;
            let g = rgb[idx + 1] as i16;
            let b = rgb[idx + 2] as i16;
            if g > 150 && (g - r) > 60 && (g - b) > 60 {
                green_cnt += 1;
            }
            total += 1;
        }
    }
    if total == 0 {
        return false;
    }
    (green_cnt as f64 / total as f64) > 0.0012
}

/// Detect Meta Quest's 3 horizontal pulsing white loading dots on a scaled RGB24 frame (width=320).
fn detect_quest_three_dots_rgb(rgb: &[u8], w: usize, h: usize) -> bool {
    let y0 = ((h as f64) * 0.48) as usize;
    let y1 = ((h as f64) * 0.82) as usize;
    let x0 = ((w as f64) * 0.32) as usize;
    let x1 = ((w as f64) * 0.72) as usize;
    if y1 <= y0 + 6 || x1 <= x0 + 10 {
        return false;
    }
    let rw = x1 - x0;
    let rh = y1 - y0;

    // Build grayscale + low-saturation mask
    let mut gray = vec![0u8; rw * rh];
    let mut neutral = vec![false; rw * rh];
    for ry in 0..rh {
        let sy = y0 + ry;
        for rx in 0..rw {
            let sx = x0 + rx;
            let idx = (sy * w + sx) * 3;
            let r = rgb[idx];
            let g = rgb[idx + 1];
            let b = rgb[idx + 2];
            let max_c = r.max(g).max(b);
            let min_c = r.min(g).min(b);
            let luma = ((r as u16 * 77 + g as u16 * 150 + b as u16 * 29) >> 8) as u8;
            let sat = if max_c == 0 { 0 } else { ((max_c - min_c) as u16 * 255 / max_c as u16) as u8 };
            gray[ry * rw + rx] = luma;
            neutral[ry * rw + rx] = luma > 155 && sat < 65;
        }
    }

    // Local background contrast check (dots stand out > 35 luma above 5px ring around them)
    let mut bin = vec![false; rw * rh];
    for ry in 4..(rh - 4) {
        for rx in 4..(rw - 4) {
            let i = ry * rw + rx;
            if !neutral[i] {
                continue;
            }
            let bg = (gray[(ry - 4) * rw + rx] as u16
                + gray[(ry + 4) * rw + rx] as u16
                + gray[ry * rw + (rx - 4)] as u16
                + gray[ry * rw + (rx + 4)] as u16)
                / 4;
            if (gray[i] as i16) - (bg as i16) > 32 {
                bin[i] = true;
            }
        }
    }

    // Connected components (4-connected flood fill)
    let mut visited = vec![false; rw * rh];
    let mut dots: Vec<(f64, f64)> = Vec::new();
    let mut stack: Vec<(usize, usize)> = Vec::new();

    for ry in 1..(rh - 1) {
        for rx in 1..(rw - 1) {
            let idx = ry * rw + rx;
            if !bin[idx] || visited[idx] {
                continue;
            }
            visited[idx] = true;
            stack.clear();
            stack.push((rx, ry));
            let (mut min_x, mut max_x, mut min_y, mut max_y) = (rx, rx, ry, ry);
            let (mut sum_x, mut sum_y, mut area) = (0usize, 0usize, 0usize);

            while let Some((cx, cy)) = stack.pop() {
                min_x = min_x.min(cx);
                max_x = max_x.max(cx);
                min_y = min_y.min(cy);
                max_y = max_y.max(cy);
                sum_x += cx;
                sum_y += cy;
                area += 1;

                for (nx, ny) in [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ] {
                    if nx < rw && ny < rh {
                        let ni = ny * rw + nx;
                        if bin[ni] && !visited[ni] {
                            visited[ni] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }

            let bw = max_x - min_x + 1;
            let bh = max_y - min_y + 1;
            if (1..=8).contains(&bw) && (1..=8).contains(&bh) && area >= 2 && area <= 45 {
                let aspect = bw as f64 / bh as f64;
                if (0.5..=2.0).contains(&aspect) {
                    dots.push((sum_x as f64 / area as f64, sum_y as f64 / area as f64));
                }
            }
        }
    }

    if dots.len() < 3 {
        return false;
    }
    dots.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    let min_dx = (w as f64) * 0.014;
    let max_dx = (w as f64) * 0.045;
    let max_dy = ((h as f64) * 0.012).max(2.5);

    for i in 0..dots.len() {
        for j in (i + 1)..dots.len() {
            let dx1 = dots[j].0 - dots[i].0;
            if dx1 < min_dx || dx1 > max_dx || (dots[j].1 - dots[i].1).abs() > max_dy {
                continue;
            }
            for k in (j + 1)..dots.len() {
                let dx2 = dots[k].0 - dots[j].0;
                if dx2 < min_dx || dx2 > max_dx || (dots[k].1 - dots[j].1).abs() > max_dy {
                    continue;
                }
                if (dx1 - dx2).abs() > (dx1 * 0.28).max(2.0) {
                    continue;
                }
                // Ensure isolated triplet (no 4th blob right beside them in the same band)
                let band_y = (dots[i].1 + dots[j].1 + dots[k].1) / 3.0;
                let left_b = dots[i].0 - dx1 * 1.4;
                let right_b = dots[k].0 + dx2 * 1.4;
                let neighbors = dots
                    .iter()
                    .enumerate()
                    .filter(|(m, d)| {
                        *m != i
                            && *m != j
                            && *m != k
                            && (d.1 - band_y).abs() <= ((h as f64) * 0.03).max(5.0)
                            && d.0 >= left_b
                            && d.0 <= right_b
                    })
                    .count();
                if neighbors == 0 {
                    // Background darkness/neutrality guard around middle dot
                    let cx = dots[j].0 as usize;
                    let cy = band_y as usize;
                    let pad = 8usize;
                    let mut v_sum: u64 = 0;
                    let mut s_sum: u64 = 0;
                    let mut cnt: u64 = 0;
                    for py in cy.saturating_sub(pad)..(cy + pad).min(rh) {
                        for px in cx.saturating_sub(pad)..(cx + pad).min(rw) {
                            let sx = x0 + px;
                            let sy = y0 + py;
                            let p_idx = (sy * w + sx) * 3;
                            let r = rgb[p_idx];
                            let g = rgb[p_idx + 1];
                            let b = rgb[p_idx + 2];
                            let mx = r.max(g).max(b);
                            let mn = r.min(g).min(b);
                            let sat = if mx == 0 { 0 } else { (mx - mn) as u64 * 255 / mx as u64 };
                            v_sum += mx as u64;
                            s_sum += sat;
                            cnt += 1;
                        }
                    }
                    if cnt > 0 {
                        let avg_v = v_sum as f64 / cnt as f64;
                        let avg_s = s_sum as f64 / cnt as f64;
                        if avg_v < 115.0 || (avg_s < 75.0 && avg_v < 155.0) {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

pub fn check_audio_full_clip(
    ffmpeg: &Path,
    video_path: &str,
    start_sec: f64,
    end_sec: f64,
) -> (bool, String, Option<f64>) {
    let dur = (end_sec - start_sec).max(1.0);
    let mut cmd = Command::new(ffmpeg);
    hide_console(&mut cmd);
    let out = cmd
        .args([
            "-ss",
            &format!("{:.3}", start_sec.max(0.0)),
            "-t",
            &format!("{:.3}", dur),
            "-i",
            video_path,
            "-af",
            "volumedetect",
            "-vn",
            "-f",
            "null",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output();

    let Ok(output) = out else {
        return (false, "OK".into(), None);
    };
    let text = String::from_utf8_lossy(&output.stderr);
    let re_mean = Regex::new(r"mean_volume:\s*([-\d\.]+)\s*dB").unwrap();
    let re_max = Regex::new(r"max_volume:\s*([-\d\.]+)\s*dB").unwrap();

    let mean_db = re_mean.captures(&text).and_then(|c| c[1].parse::<f64>().ok());
    let max_db = re_max.captures(&text).and_then(|c| c[1].parse::<f64>().ok());

    if text.contains("does not contain any stream") || (mean_db.is_none() && max_db.is_none()) {
        return (true, "⚠ NO AUDIO".into(), None);
    }

    let m_db = mean_db.unwrap_or(-91.0);
    let x_db = max_db.unwrap_or(-91.0);
    if x_db <= -35.0 || (m_db <= -48.0 && x_db <= -25.0) {
        return (true, "⚠ MUTED".into(), Some((m_db * 10.0).round() / 10.0));
    }
    (false, "OK".into(), Some((m_db * 10.0).round() / 10.0))
}

pub fn extract_frame_jpeg_b64(ffmpeg: &Path, video_path: &str, t_sec: f64) -> String {
    let mut cmd = Command::new(ffmpeg);
    hide_console(&mut cmd);
    let out = cmd
        .args([
            "-ss",
            &format!("{:.3}", t_sec.max(0.0)),
            "-i",
            video_path,
            "-frames:v",
            "1",
            "-vf",
            "scale=640:-2",
            "-f",
            "image2pipe",
            "-vcodec",
            "mjpeg",
            "-q:v",
            "4",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();

    match out {
        Ok(o) if !o.stdout.is_empty() => format!("data:image/jpeg;base64,{}", B64.encode(&o.stdout)),
        _ => String::new(),
    }
}

pub fn analyze_video(app: &AppHandle, video_path: &str) -> Result<AnalysisResult, String> {
    let ffmpeg = find_binary(app, "ffmpeg.exe");
    let (duration, src_w, src_h) = probe_duration_and_dims(&ffmpeg, video_path)?;
    let fname = Path::new(video_path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| video_path.to_string());

    // Stream 5 fps scaled to 320px width for fast, pure-Rust scanning
    let scaled_w: usize = 320;
    let scaled_h: usize = (((src_h as f64 / src_w.max(1) as f64) * scaled_w as f64).round() as usize / 2 * 2).max(2);
    let frame_bytes = scaled_w * scaled_h * 3;
    let est_frames = ((duration * 5.0).ceil() as usize).max(1);

    let mut cmd = Command::new(&ffmpeg);
    hide_console(&mut cmd);
    let mut child = cmd
        .args([
            "-i",
            video_path,
            "-vf",
            &format!("fps=5,scale={}:{}", scaled_w, scaled_h),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-loglevel",
            "error",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to spawn ffmpeg analyzer: {e}"))?;

    let mut stdout = child.stdout.take().ok_or("Failed to capture ffmpeg stdout")?;
    let mut buf = vec![0u8; frame_bytes];

    let mut three_dot_hits: Vec<f64> = Vec::new();
    let mut black_fades: Vec<(f64, f64)> = Vec::new();
    let mut in_black = false;
    let mut black_start = 0.0;
    let mut metrics_samples: Vec<(f64, bool)> = Vec::new();

    let mut idx: usize = 0;
    while stdout.read_exact(&mut buf).is_ok() {
        let t = idx as f64 / 5.0;

        // 1. Mean luma for black fade detection
        let mut luma_sum: u64 = 0;
        let mut px_cnt: u64 = 0;
        for chunk in buf.chunks_exact(12) {
            luma_sum += (chunk[0] as u64 * 77 + chunk[1] as u64 * 150 + chunk[2] as u64 * 29) >> 8;
            px_cnt += 1;
        }
        let mean_luma = if px_cnt > 0 { luma_sum as f64 / px_cnt as f64 } else { 255.0 };
        if mean_luma <= 18.0 {
            if !in_black {
                in_black = true;
                black_start = t;
            }
        } else if in_black {
            in_black = false;
            if (t - black_start) >= 0.05 {
                black_fades.push((black_start, t));
            }
        }

        // 2. Strict 3-dot loading check in first 35s
        if t <= 35.0_f64.min(duration * 0.45) && detect_quest_three_dots_rgb(&buf, scaled_w, scaled_h) {
            three_dot_hits.push(t);
        }

        // 3. OVR Metrics HUD check every 1.0s
        if idx % 5 == 0 {
            metrics_samples.push((t, has_ovr_metrics_hud_rgb(&buf, scaled_w, scaled_h)));
        }

        if idx % 10 == 0 {
            let pct = ((idx as f64 / est_frames as f64) * 100.0).min(99.0);
            let _ = app.emit(
                "progress",
                ProgressEvent {
                    kind: "analyze".into(),
                    label: format!("Analyzing {} — {:.1}s / {:.1}s ({:.0}%)", fname, t, duration, pct),
                    percent: pct,
                },
            );
        }
        idx += 1;
    }
    if in_black {
        let t_end = idx as f64 / 5.0;
        if (t_end - black_start) >= 0.05 {
            black_fades.push((black_start, t_end));
        }
    }
    let _ = child.wait();

    // Strict 3-dot start clustering
    let mut clusters: Vec<Vec<f64>> = Vec::new();
    for t_hit in three_dot_hits {
        if let Some(last) = clusters.last_mut() {
            if (t_hit - *last.last().unwrap()) <= 1.2 {
                last.push(t_hit);
                continue;
            }
        }
        clusters.push(vec![t_hit]);
    }
    let start_time = clusters
        .into_iter()
        .find(|c| c.len() >= 3)
        .map(|c| c[0])
        .unwrap_or(0.0);

    // Ending black fade (last black fade in second half of video)
    let end_time = black_fades
        .iter()
        .rev()
        .find(|(bs, _)| *bs >= (duration * 0.5).max(start_time + 1.0))
        .map(|(bs, _)| *bs)
        .unwrap_or(duration);

    let start_r = (start_time * 100.0).round() / 100.0;
    let end_r = (end_time.max(start_r + 0.1).min(duration) * 100.0).round() / 100.0;
    let kept = (end_r - start_r).max(0.0);
    let trimmed = (duration - kept).max(0.0);

    // OVR Metrics coverage over kept clip
    let kept_m: Vec<bool> = metrics_samples
        .iter()
        .filter(|(t, _)| *t >= start_r && *t <= end_r)
        .map(|(_, f)| *f)
        .collect();
    let has_metrics = if kept_m.is_empty() {
        false
    } else {
        let hits = kept_m.iter().filter(|&&f| f).count();
        (hits as f64 / kept_m.len() as f64) >= 0.40
    };

    // Full-clip audio/silence check
    let (has_audio_issue, audio_status, mean_vol) = check_audio_full_clip(&ffmpeg, video_path, start_r, end_r);

    // Cut preview thumbnails
    let start_thumb = extract_frame_jpeg_b64(&ffmpeg, video_path, start_r);
    let end_thumb = extract_frame_jpeg_b64(&ffmpeg, video_path, (end_r - 0.1).max(0.0));

    let _ = app.emit(
        "progress",
        ProgressEvent {
            kind: "analyze".into(),
            label: format!("Finished analyzing {}", fname),
            percent: 100.0,
        },
    );

    Ok(AnalysisResult {
        video_path: video_path.to_string(),
        file_name: fname,
        duration,
        start_time: start_r,
        end_time: end_r,
        kept_duration: kept,
        trimmed_duration: trimmed,
        has_metrics_overlay: has_metrics,
        has_audio_issue,
        audio_status,
        mean_volume_db: mean_vol,
        start_thumb_b64: start_thumb,
        end_thumb_b64: end_thumb,
    })
}

pub fn trim_video(
    app: &AppHandle,
    input_path: &str,
    output_path: &str,
    start_sec: f64,
    end_sec: f64,
) -> Result<(), String> {
    let ffmpeg = find_binary(app, "ffmpeg.exe");
    if let Some(parent) = Path::new(output_path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let dur = (end_sec - start_sec).max(0.1);
    let out_name = Path::new(output_path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| output_path.to_string());

    let mut cmd = Command::new(&ffmpeg);
    hide_console(&mut cmd);
    let mut child = cmd
        .args([
            "-y",
            "-ss",
            &format!("{:.3}", start_sec.max(0.0)),
            "-i",
            input_path,
            "-t",
            &format!("{:.3}", dur),
            "-c:v",
            "libx264",
            "-preset",
            "fast",
            "-crf",
            "18",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-progress",
            "pipe:1",
            "-nostats",
            "-loglevel",
            "warning",
            output_path,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to start FFmpeg export: {e}"))?;

    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines().flatten() {
            let l = line.trim();
            if let Some(us_str) = l.strip_prefix("out_time_us=") {
                if let Ok(us) = us_str.parse::<f64>() {
                    let pct = ((us / 1_000_000.0) / dur * 100.0).clamp(0.0, 100.0);
                    let _ = app.emit(
                        "progress",
                        ProgressEvent {
                            kind: "export".into(),
                            label: format!("Exporting {} — {:.0}%", out_name, pct),
                            percent: pct,
                        },
                    );
                }
            } else if l == "progress=end" {
                let _ = app.emit(
                    "progress",
                    ProgressEvent {
                        kind: "export".into(),
                        label: format!("Exported {}", out_name),
                        percent: 100.0,
                    },
                );
            }
        }
    }

    let status = child.wait().map_err(|e| format!("FFmpeg wait error: {e}"))?;
    if !status.success() {
        return Err("FFmpeg export failed. Check that the input video is valid.".into());
    }
    Ok(())
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressResult {
    pub input_path: String,
    pub output_path: String,
    pub original_mb: f64,
    pub compressed_mb: f64,
    pub skipped: bool,
    pub resolution_scaled: bool,
}

fn run_ffmpeg_pass_with_progress(
    app: &AppHandle,
    ffmpeg: &Path,
    args: &[String],
    dur: f64,
    label_prefix: &str,
    pct_offset: f64,
    pct_span: f64,
) -> Result<(), String> {
    let mut cmd = Command::new(ffmpeg);
    hide_console(&mut cmd);
    let mut child = cmd
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to start FFmpeg compression: {e}"))?;

    if let Some(stdout) = child.stdout.take() {
        let reader = BufReader::new(stdout);
        for line in reader.lines().flatten() {
            let l = line.trim();
            if let Some(us_str) = l.strip_prefix("out_time_us=") {
                if let Ok(us) = us_str.parse::<f64>() {
                    let frac = ((us / 1_000_000.0) / dur).clamp(0.0, 1.0);
                    let pct = (pct_offset + frac * pct_span).clamp(0.0, 100.0);
                    let _ = app.emit(
                        "progress",
                        ProgressEvent {
                            kind: "compress".into(),
                            label: format!("{} — {:.0}%", label_prefix, pct),
                            percent: pct,
                        },
                    );
                }
            }
        }
    }

    let status = child.wait().map_err(|e| format!("FFmpeg wait error: {e}"))?;
    if !status.success() {
        return Err("FFmpeg compression pass failed. Verify the input video is readable.".into());
    }
    Ok(())
}

pub fn compress_video_to_target_mb(
    app: &AppHandle,
    temp_dir: &Path,
    input_path: &str,
    output_path: &str,
    target_mb: f64,
) -> Result<CompressResult, String> {
    let orig_bytes = std::fs::metadata(input_path)
        .map_err(|e| format!("Cannot read video file: {e}"))?
        .len();
    let original_mb = ((orig_bytes as f64) / (1024.0 * 1024.0) * 100.0).round() / 100.0;

    if original_mb <= target_mb {
        return Ok(CompressResult {
            input_path: input_path.to_string(),
            output_path: input_path.to_string(),
            original_mb,
            compressed_mb: original_mb,
            skipped: true,
            resolution_scaled: false,
        });
    }

    let ffmpeg = find_binary(app, "ffmpeg.exe");
    let (duration, _src_w, src_h) = probe_duration_and_dims(&ffmpeg, input_path)?;
    let dur = duration.max(1.0);

    // Reserve safe headroom for MP4 container muxing overhead so final size is strictly < target_mb
    let safe_mb = (target_mb - 1.5).max(1.0);
    let total_kbps = (safe_mb * 8192.0) / dur;

    // Adaptive audio bitrate (mono 32k for very long 30-90+ min recordings)
    let (audio_kbps, audio_mono): (u32, bool) = if total_kbps < 180.0 {
        (32, true)
    } else if total_kbps < 350.0 {
        (48, true)
    } else if total_kbps < 650.0 {
        (64, false)
    } else {
        (96, false)
    };

    // No artificial 180k floor: allow down to 35k so even 1-hour+ recordings fit strictly under 49 MB
    let mut video_kbps: u32 = ((total_kbps - audio_kbps as f64).max(35.0)).round() as u32;

    // Progressive resolution & FPS scaling so low-bitrate long videos stay readable instead of blocky
    let mut vf_filter: Option<String> = None;
    let mut resolution_scaled = false;
    if video_kbps < 220 && src_h > 360 {
        vf_filter = Some("scale=-2:360,fps=15".into());
        resolution_scaled = true;
    } else if video_kbps < 450 && src_h > 480 {
        vf_filter = Some("scale=-2:480,fps=20".into());
        resolution_scaled = true;
    } else if video_kbps < 850 && src_h > 540 {
        vf_filter = Some("scale=-2:540,fps=24".into());
        resolution_scaled = true;
    } else if video_kbps < 1500 && src_h > 720 {
        vf_filter = Some("scale=-2:720,fps=30".into());
        resolution_scaled = true;
    }

    if let Some(parent) = Path::new(output_path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let in_name = Path::new(input_path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| input_path.to_string());

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let pass_prefix = temp_dir
        .join(format!("ffmpeg2pass_{}_{}", std::process::id(), stamp))
        .to_string_lossy()
        .to_string();
    let null_sink = if cfg!(windows) { "NUL" } else { "/dev/null" };

    // Up to 2 attempts: 2-pass target encode + automatic ratio correction if rate-control slightly overshoots
    let mut compressed_mb = original_mb;
    for attempt in 0..2 {
        let maxrate_kbps: u32 = ((video_kbps as f64) * 1.08).round().max(video_kbps as f64) as u32;
        let bufsize_kbps: u32 = video_kbps * 2;
        let preset = if attempt == 0 { "medium" } else { "fast" };
        let p1_label = if attempt == 0 {
            format!("Compressing {} (Pass 1/2)", in_name)
        } else {
            format!("Tightening {} under {:.0} MB (Pass 1/2)", in_name, target_mb)
        };
        let p2_label = if attempt == 0 {
            format!("Compressing {} (Pass 2/2)", in_name)
        } else {
            format!("Tightening {} under {:.0} MB (Pass 2/2)", in_name, target_mb)
        };

        let mut pass1_args: Vec<String> = vec![
            "-y".into(),
            "-i".into(),
            input_path.into(),
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            preset.into(),
            "-b:v".into(),
            format!("{}k", video_kbps),
            "-maxrate".into(),
            format!("{}k", maxrate_kbps),
            "-bufsize".into(),
            format!("{}k", bufsize_kbps),
            "-pix_fmt".into(),
            "yuv420p".into(),
        ];
        if let Some(ref vf) = vf_filter {
            pass1_args.push("-vf".into());
            pass1_args.push(vf.clone());
        }
        pass1_args.extend([
            "-pass".into(),
            "1".into(),
            "-passlogfile".into(),
            pass_prefix.clone(),
            "-an".into(),
            "-f".into(),
            "mp4".into(),
            "-progress".into(),
            "pipe:1".into(),
            "-nostats".into(),
            "-loglevel".into(),
            "warning".into(),
            null_sink.into(),
        ]);

        run_ffmpeg_pass_with_progress(app, &ffmpeg, &pass1_args, dur, &p1_label, 0.0, 45.0)?;

        let mut pass2_args: Vec<String> = vec![
            "-y".into(),
            "-i".into(),
            input_path.into(),
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            preset.into(),
            "-b:v".into(),
            format!("{}k", video_kbps),
            "-maxrate".into(),
            format!("{}k", maxrate_kbps),
            "-bufsize".into(),
            format!("{}k", bufsize_kbps),
            "-pix_fmt".into(),
            "yuv420p".into(),
        ];
        if let Some(ref vf) = vf_filter {
            pass2_args.push("-vf".into());
            pass2_args.push(vf.clone());
        }
        pass2_args.extend([
            "-pass".into(),
            "2".into(),
            "-passlogfile".into(),
            pass_prefix.clone(),
            "-movflags".into(),
            "+faststart".into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            format!("{}k", audio_kbps),
        ]);
        if audio_mono {
            pass2_args.push("-ac".into());
            pass2_args.push("1".into());
        }
        pass2_args.extend([
            "-progress".into(),
            "pipe:1".into(),
            "-nostats".into(),
            "-loglevel".into(),
            "warning".into(),
            output_path.into(),
        ]);

        let pass2_res = run_ffmpeg_pass_with_progress(app, &ffmpeg, &pass2_args, dur, &p2_label, 45.0, 55.0);

        let _ = std::fs::remove_file(format!("{}-0.log", pass_prefix));
        let _ = std::fs::remove_file(format!("{}-0.log.mbtree", pass_prefix));

        pass2_res?;

        let comp_bytes = std::fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);
        compressed_mb = ((comp_bytes as f64) / (1024.0 * 1024.0) * 100.0).round() / 100.0;

        if compressed_mb <= target_mb {
            break;
        }
        // Overshot target_mb: scale video bitrate down proportionally and re-encode strictly under cap
        let ratio = ((target_mb - 1.5).max(1.0) / compressed_mb).clamp(0.35, 0.92);
        video_kbps = ((video_kbps as f64) * ratio).max(30.0).round() as u32;
    }

    let _ = app.emit(
        "progress",
        ProgressEvent {
            kind: "compress".into(),
            label: format!("Compressed {} ({:.1} MB -> {:.1} MB)", in_name, original_mb, compressed_mb),
            percent: 100.0,
        },
    );

    Ok(CompressResult {
        input_path: input_path.to_string(),
        output_path: output_path.to_string(),
        original_mb,
        compressed_mb,
        skipped: false,
        resolution_scaled,
    })
}
