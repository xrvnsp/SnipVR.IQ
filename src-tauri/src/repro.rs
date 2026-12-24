use chrono::{Datelike, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use regex::Regex;
use serde::Serialize;

pub const FREEAURA_PKG: &str = "com.skillveri.FreeAura";
pub const FREEAURA_STC_DIR: &str = "/sdcard/Android/data/com.skillveri.FreeAura/files/STCLogs";

#[derive(Debug, Clone, Serialize)]
pub struct ReproStep {
    pub step_num: usize,
    pub ts: String,
    pub delta_str: String,
    pub category: String,
    pub summary: String,
    pub is_error: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReproReport {
    pub package: String,
    pub pid: String,
    pub window: String,
    pub duration_str: String,
    pub app_version: Option<String>,
    pub source: String,
    pub steps: Vec<ReproStep>,
    pub markdown: String,
}

#[derive(Debug, Clone)]
pub struct ParsedEvent {
    pub ts_display: String,
    pub epoch_ms: Option<i64>,
    pub category: String,
    pub summary: String,
    pub is_error: bool,
}

#[derive(Debug, Clone)]
pub struct StcParsedFile {
    pub file_name: String,
    pub app_version: Option<String>,
    pub start_ts: String,
    pub end_ts: String,
    pub duration_str: String,
    pub filtered_lines: Vec<String>,
    pub error_count: usize,
    pub events: Vec<ParsedEvent>,
}

/// Parse date from STCClient_YYYY-MM-DD_HH-mm-ss.log filename.
pub fn parse_stc_filename_date(file_name: &str) -> Option<NaiveDate> {
    let re = Regex::new(r"STCClient_(\d{4})-(\d{2})-(\d{2})_\d{2}-\d{2}-\d{2}\.log").ok()?;
    let c = re.captures(file_name)?;
    let y = c[1].parse::<i32>().ok()?;
    let m = c[2].parse::<u32>().ok()?;
    let d = c[3].parse::<u32>().ok()?;
    NaiveDate::from_ymd_opt(y, m, d)
}

/// Extract app version from STCLogs header lines (first ~25 lines only, never leaking user/server info).
pub fn extract_app_version_from_header(lines: &[&str]) -> Option<String> {
    let re_labeled = Regex::new(
        r"(?i)(?:app(?:lication)?\s*version|version|ver|build\s*version)\s*[:=]\s*v?([0-9]+(?:\.[0-9]+){1,3}(?:[-+][A-Za-z0-9._-]+)?)",
    )
    .ok()?;
    let re_v_prefixed =
        Regex::new(r"(?i)(?:FreeAura|STCClient)\s+v([0-9]+(?:\.[0-9]+){1,3}(?:[-+][A-Za-z0-9._-]+)?)")
            .ok()?;

    for ln in lines.iter().take(25) {
        if let Some(c) = re_labeled.captures(ln) {
            return Some(c[1].to_string());
        }
        if let Some(c) = re_v_prefixed.captures(ln) {
            return Some(c[1].to_string());
        }
    }
    None
}

/// Detect Unity stack trace lines (printed after Debug.Log in logcat) so they are ignored.
pub fn is_unity_stack_trace_line(msg: &str) -> bool {
    let t = msg.trim();
    if t.is_empty() {
        return true;
    }
    if t.starts_with("at ")
        || t.starts_with("(at ")
        || t.starts_with("(Filename:")
        || t.starts_with("UnityEngine.")
        || t.starts_with("UnityEditor.")
        || t.starts_with("System.")
        || t.starts_with("Rethrow as ")
        || t.starts_with("--- End of stack trace")
        || t.starts_with("0x")
    {
        return true;
    }
    // Typical Unity managed stack frame: "Namespace.Class:Method (Args)" or "Class:Method()"
    if let Some(colon) = t.find(':') {
        let before = &t[..colon];
        let after = &t[colon + 1..];
        if !before.is_empty()
            && !before.contains(' ')
            && !before.contains('[')
            && after.contains('(')
            && after.contains(')')
        {
            return true;
        }
    }
    false
}

/// Strip everything up to and including "[QA_STEP] " (case-insensitive).
pub fn extract_qa_step_text(line: &str) -> Option<String> {
    let low = line.to_lowercase();
    let idx = low.find("[qa_step]")?;
    let rest = line[idx + "[qa_step]".len()..].trim();
    if rest.is_empty() {
        None
    } else {
        Some(rest.to_string())
    }
}

/// Parse threadtime logcat timestamp: "MM-DD HH:MM:SS.mmm ..." -> ("MM-DD HH:MM:SS.mmm", epoch_ms).
pub fn parse_logcat_ts(line: &str, ref_year: i32) -> Option<(String, i64)> {
    let b = line.as_bytes();
    if b.len() < 18 {
        return None;
    }
    if b[2] != b'-' || b[5] != b' ' || b[8] != b':' || b[11] != b':' || b[14] != b'.' {
        return None;
    }
    let mo = line.get(0..2)?.parse::<u32>().ok()?;
    let dd = line.get(3..5)?.parse::<u32>().ok()?;
    let hh = line.get(6..8)?.parse::<u32>().ok()?;
    let mm = line.get(9..11)?.parse::<u32>().ok()?;
    let ss = line.get(12..14)?.parse::<u32>().ok()?;
    let ms = line.get(15..18)?.parse::<u32>().ok()?;
    let date = NaiveDate::from_ymd_opt(ref_year, mo, dd)?;
    let time = NaiveTime::from_hms_milli_opt(hh, mm, ss, ms)?;
    let dt = NaiveDateTime::new(date, time);
    let ts_display = line.get(0..18)?.to_string();
    Some((ts_display, dt.and_utc().timestamp_millis()))
}

/// Parse STCLogs time prefix: "HH:mm:ss.fff ..." -> (NaiveTime, rest_of_line).
fn parse_stc_line_time(line: &str) -> Option<(NaiveTime, &str)> {
    let b = line.as_bytes();
    if b.len() < 12 {
        return None;
    }
    if b[2] != b':' || b[5] != b':' || b[8] != b'.' {
        return None;
    }
    let hh = line.get(0..2)?.parse::<u32>().ok()?;
    let mm = line.get(3..5)?.parse::<u32>().ok()?;
    let ss = line.get(6..8)?.parse::<u32>().ok()?;
    let ms = line.get(9..12)?.parse::<u32>().ok()?;
    let t = NaiveTime::from_hms_milli_opt(hh, mm, ss, ms)?;
    let rest = line.get(12..).unwrap_or("").trim();
    Some((t, rest))
}

pub fn format_delta_ms(delta_ms: i64) -> String {
    let ms = delta_ms.max(0);
    if ms < 1000 {
        format!("+{}ms", ms)
    } else if ms < 60_000 {
        format!("+{:.1}s", (ms as f64) / 1000.0)
    } else if ms < 3_600_000 {
        let total_s = (ms + 500) / 1000;
        format!("+{}m {:02}s", total_s / 60, total_s % 60)
    } else {
        let total_s = (ms + 500) / 1000;
        format!("+{}h {:02}m {:02}s", total_s / 3600, (total_s % 3600) / 60, total_s % 60)
    }
}

fn fmt_duration_ms(dur_ms: i64) -> String {
    let total = (dur_ms.max(0) + 500) / 1000;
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

fn is_crash_or_exception_line(low: &str) -> bool {
    low.contains("fatal exception")
        || low.contains("fatal signal")
        || low.contains("anr in ")
        || low.contains("nullreferenceexception")
        || low.contains("exception:")
        || low.contains("unhandled")
        || low.contains("outofmemory")
        || low.contains("sigsegv")
        || low.contains("sigabrt")
        || low.contains("[fatal]")
        || low.contains("[error]")
}

/// Parse an STCLogs file (STCClient_YYYY-MM-DD_HH-mm-ss.log).
/// Handles midnight rollover and exports ONLY [QA_STEP], [ERROR], and [FATAL] lines.
pub fn parse_stc_log_content(file_name: &str, content: &str, fallback_year: i32) -> StcParsedFile {
    let raw_lines: Vec<&str> = content.lines().collect();
    let app_version = extract_app_version_from_header(&raw_lines);
    let mut cur_date = parse_stc_filename_date(file_name)
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(fallback_year, 1, 1).unwrap());

    let mut prev_ms_of_day: Option<i64> = None;
    let mut first_ts: Option<(String, i64)> = None;
    let mut last_ts: Option<(String, i64)> = None;
    let mut filtered_lines: Vec<String> = Vec::new();
    let mut events: Vec<ParsedEvent> = Vec::new();
    let mut error_count = 0usize;

    for raw in raw_lines {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((t, body)) = parse_stc_line_time(trimmed) else {
            continue;
        };

        let ms_of_day = (t.num_seconds_from_midnight() as i64) * 1000 + (t.nanosecond() as i64) / 1_000_000;
        if let Some(prev) = prev_ms_of_day {
            // Midnight wrap detection (clock jumped backward by > 1 hour, e.g. 23:59 -> 00:00)
            if ms_of_day + 3_600_000 < prev {
                if let Some(next_day) = cur_date.succ_opt() {
                    cur_date = next_day;
                }
            }
        }
        prev_ms_of_day = Some(ms_of_day);

        let dt = NaiveDateTime::new(cur_date, t);
        let epoch_ms = dt.and_utc().timestamp_millis();
        let ts_display = format!("{} {}", cur_date.format("%m-%d"), t.format("%H:%M:%S%.3f"));

        if first_ts.is_none() {
            first_ts = Some((ts_display.clone(), epoch_ms));
        }
        last_ts = Some((ts_display.clone(), epoch_ms));

        let low = body.to_lowercase();
        let has_qa_step = low.contains("[qa_step]");
        let is_err_tag = low.contains("[error]") || low.contains("[fatal]");

        // Privacy rule: ONLY keep [QA_STEP], [ERROR], and [FATAL] lines from STCLogs
        if !has_qa_step && !is_err_tag {
            continue;
        }

        // Store normalized threadtime-like filtered line so saving/trimming never leaks user/server lines
        filtered_lines.push(format!("{} {}", ts_display, body));

        if has_qa_step {
            if let Some(step_text) = extract_qa_step_text(body) {
                events.push(ParsedEvent {
                    ts_display,
                    epoch_ms: Some(epoch_ms),
                    category: "QA STEP".to_string(),
                    summary: step_text.chars().take(180).collect(),
                    is_error: false,
                });
            }
        } else if is_err_tag {
            error_count += 1;
            let cat = if low.contains("[fatal]") {
                "FATAL"
            } else {
                "CRASH / ERROR"
            };
            events.push(ParsedEvent {
                ts_display,
                epoch_ms: Some(epoch_ms),
                category: cat.to_string(),
                summary: body.chars().take(180).collect(),
                is_error: true,
            });
        }
    }

    let start_ts = first_ts.as_ref().map(|x| x.0.clone()).unwrap_or_else(|| "Unknown".into());
    let end_ts = last_ts.as_ref().map(|x| x.0.clone()).unwrap_or_else(|| "Unknown".into());
    let dur_ms = match (&first_ts, &last_ts) {
        (Some((_, a)), Some((_, b))) => (b - a).max(0),
        _ => 0,
    };

    StcParsedFile {
        file_name: file_name.to_string(),
        app_version,
        start_ts,
        end_ts,
        duration_str: fmt_duration_ms(dur_ms),
        filtered_lines,
        error_count,
        events,
    }
}

/// Extract events from logcat lines (either milestone-only mode when [QA_STEP] is present, or legacy heuristics for other apps).
pub fn parse_logcat_events(lines: &[String], ref_year: i32, force_milestone_mode: bool) -> (Vec<ParsedEvent>, bool) {
    let has_milestones = force_milestone_mode
        || lines.iter().any(|ln| ln.to_lowercase().contains("[qa_step]"));

    let mut events: Vec<ParsedEvent> = Vec::new();
    let mut prev_ms: Option<i64> = None;
    let mut year = ref_year;

    for ln in lines {
        let (ts_display, epoch_ms) = match parse_logcat_ts(ln, year) {
            Some((disp, mut ems)) => {
                // Handle year wrap (Dec 31 -> Jan 01) if ever encountered
                if let Some(prev) = prev_ms {
                    if ems + 86_400_000 * 300 < prev {
                        year += 1;
                        if let Some((_, ems2)) = parse_logcat_ts(ln, year) {
                            ems = ems2;
                        }
                    }
                }
                prev_ms = Some(ems);
                (disp, Some(ems))
            }
            None => (String::new(), None),
        };

        let msg = if let Some(pos) = ln.find(": ") {
            ln[pos + 2..].trim()
        } else {
            ln.trim()
        };
        if msg.is_empty() {
            continue;
        }

        let low = ln.to_lowercase();

        if has_milestones {
            // Milestone mode: ONLY [QA_STEP] + crashes/exceptions/ANRs. Ignore Unity stack traces and all other lines!
            if low.contains("[qa_step]") {
                if let Some(step_text) = extract_qa_step_text(msg) {
                    events.push(ParsedEvent {
                        ts_display,
                        epoch_ms,
                        category: "QA STEP".to_string(),
                        summary: step_text.chars().take(180).collect(),
                        is_error: false,
                    });
                }
            } else if !is_unity_stack_trace_line(msg) && is_crash_or_exception_line(&low) {
                events.push(ParsedEvent {
                    ts_display,
                    epoch_ms,
                    category: "CRASH / ERROR".to_string(),
                    summary: msg.chars().take(180).collect(),
                    is_error: true,
                });
            }
            continue;
        }

        // Existing heuristic mode for all other apps (unchanged behavior)
        if is_unity_stack_trace_line(msg) {
            continue;
        }
        let (cat, is_err): (Option<&str>, bool) = if low.contains("fatal exception")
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
            (
                Some("NETWORK / AUTH"),
                low.contains("fail") || low.contains("error") || low.contains("timeout"),
            )
        } else if low.contains("thermal")
            || low.contains("lowmemory")
            || low.contains("guardian")
            || low.contains("boundary")
            || low.contains("tracking lost")
            || low.contains("permission")
        {
            (Some("HEADSET / OS"), low.contains("thermal") || low.contains("lowmemory"))
        } else {
            let mut ws = ln.split_whitespace();
            let level = ws.nth(4).unwrap_or("");
            if level == "E" || level == "F" {
                (Some("ERROR"), true)
            } else {
                (None, false)
            }
        };

        if let Some(category) = cat {
            events.push(ParsedEvent {
                ts_display,
                epoch_ms,
                category: category.to_string(),
                summary: msg.chars().take(160).collect(),
                is_error: is_err,
            });
        }
    }

    (events, has_milestones)
}

/// Merge and deduplicate events from logcat and/or STCLogs, compute consecutive time deltas, and build Markdown.
pub fn build_repro_report(
    package: &str,
    pid: &str,
    start_ts: &str,
    end_ts: &str,
    duration_str: &str,
    app_version: Option<String>,
    source: &str,
    mut combined_events: Vec<ParsedEvent>,
) -> ReproReport {
    // Sort chronologically when timestamps are available (stable sort preserves log order for ties)
    combined_events.sort_by(|a, b| match (a.epoch_ms, b.epoch_ms) {
        (Some(ta), Some(tb)) => ta.cmp(&tb),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });

    // Deduplicate identical steps from both sources (within 2000ms window or consecutive identical text)
    let mut deduped: Vec<ParsedEvent> = Vec::new();
    for ev in combined_events {
        let ev_norm = ev.summary.trim().to_lowercase();
        let is_dup = deduped.iter().rev().take(6).any(|prev| {
            let same_text = prev.summary.trim().to_lowercase() == ev_norm;
            let same_kind = prev.is_error == ev.is_error;
            if !same_text || !same_kind {
                return false;
            }
            match (prev.epoch_ms, ev.epoch_ms) {
                (Some(tp), Some(te)) => (te - tp).abs() <= 2000,
                _ => true,
            }
        });
        if !is_dup {
            deduped.push(ev);
            if deduped.len() >= 250 {
                break;
            }
        }
    }

    let mut steps: Vec<ReproStep> = Vec::with_capacity(deduped.len());
    let mut prev_ms: Option<i64> = None;

    for ev in deduped {
        let delta_str = match (prev_ms, ev.epoch_ms) {
            (Some(p), Some(c)) => format_delta_ms(c - p),
            _ => String::new(),
        };
        if ev.epoch_ms.is_some() {
            prev_ms = ev.epoch_ms;
        }
        steps.push(ReproStep {
            step_num: steps.len() + 1,
            ts: if ev.ts_display.is_empty() {
                start_ts.to_string()
            } else {
                ev.ts_display
            },
            delta_str,
            category: ev.category,
            summary: ev.summary,
            is_error: ev.is_error,
        });
    }

    let window = format!("{} -> {}", start_ts, end_ts);
    let mut md = format!("### Bug Repro Timeline — `{}` (PID {})\n", package, pid);
    if let Some(ref ver) = app_version {
        md.push_str(&format!("- **App Version:** {}\n", ver));
    }
    md.push_str(&format!("- **Session:** {} ({})\n", window, duration_str));
    md.push_str(&format!("- **Source:** {}\n", source));
    md.push_str(&format!("- **Extracted Events:** {}\n\n", steps.len()));

    if steps.is_empty() {
        md.push_str(
            "_No high-signal milestone, lifecycle, scene, UI, or error steps found in this session's logs. Tip: add `Debug.Log(\"[QA_STEP] ...\")` in Unity for exact button/screen trails._\n",
        );
    } else {
        for st in &steps {
            let prefix = if st.is_error { "⚠ " } else { "" };
            let delta = if st.delta_str.is_empty() {
                String::new()
            } else {
                format!(" *({})*", st.delta_str)
            };
            md.push_str(&format!(
                "{}. `[{}]`{} **{}** — {}{}\n",
                st.step_num, st.ts, delta, st.category, prefix, st.summary
            ));
        }
    }

    ReproReport {
        package: package.to_string(),
        pid: pid.to_string(),
        window,
        duration_str: duration_str.to_string(),
        app_version,
        source: source.to_string(),
        steps,
        markdown: md,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_logcat_milestones_strip_prefix_ignore_stack_and_compute_deltas() {
        let logcat_lines: Vec<String> = vec![
            "12-24 10:00:00.100  4321  4350 I Unity   : [FreeAuraMilestones.Step: 01] [QA_STEP] FreeAura | Open app".into(),
            "12-24 10:00:00.101  4321  4350 I Unity   : FreeAuraMilestones:Step(String)".into(),
            "12-24 10:00:00.102  4321  4350 I Unity   : UnityEngine.Debug:Log(Object)".into(),
            "12-24 10:00:01.000  4321  4350 I Unity   : Clicked random button in UI panel".into(),
            "12-24 10:00:02.000  4321  4350 I Unity   : SceneManager.LoadScene(MainMenu)".into(),
            "12-24 10:00:05.350  4321  4350 I Unity   : [FreeAuraMilestones.Step: 02] [QA_STEP] FreeAura | Machine on".into(),
            "12-24 10:00:15.350  4321  4350 I Unity   : [FreeAuraMilestones.Step: 03] [QA_STEP] FreeAura | Weld".into(),
            "12-24 10:01:20.350  4321  4350 I Unity   : [FreeAuraMilestones.Step: 04] [QA_STEP] FreeAura | Machine off".into(),
            "12-24 10:01:25.850  4321  4350 I Unity   : [FreeAuraMilestones.Step: 05] [QA_STEP] FreeAura | Scorecard".into(),
        ];

        let (events, is_milestone_mode) = parse_logcat_events(&logcat_lines, 2026, false);
        assert!(is_milestone_mode);
        let report = build_repro_report(
            FREEAURA_PKG,
            "4321",
            "12-24 10:00:00.100",
            "12-24 10:01:25.850",
            "1m 26s",
            None,
            "logcat",
            events,
        );

        let summaries: Vec<&str> = report.steps.iter().map(|s| s.summary.as_str()).collect();
        assert_eq!(
            summaries,
            vec![
                "FreeAura | Open app",
                "FreeAura | Machine on",
                "FreeAura | Weld",
                "FreeAura | Machine off",
                "FreeAura | Scorecard",
            ]
        );
        assert_eq!(report.steps[0].delta_str, "");
        assert_eq!(report.steps[1].delta_str, "+5.2s");
        assert_eq!(report.steps[2].delta_str, "+10.0s");
        assert_eq!(report.steps[3].delta_str, "+1m 05s");
        assert_eq!(report.steps[4].delta_str, "+5.5s");
    }

    #[test]
    fn test_stc_log_format_midnight_rollover_privacy_and_version() {
        let stc_content = "\
23:59:40.000 [INFO] === FreeAura STCClient Header | App Version: 2.4.9-rc1 ===
23:59:41.000 [INFO] Logged in user=secret@example.com server=https://internal.api
23:59:50.000 [INFO] [FreeAuraMilestones.Step: 01] [QA_STEP] FreeAura | Open app
23:59:55.500 [INFO] [FreeAuraMilestones.Step: 02] [QA_STEP] FreeAura | Machine on
00:00:05.500 [INFO] [FreeAuraMilestones.Step: 03] [QA_STEP] FreeAura | Weld
00:00:10.000 [ERROR] Torch sensor disconnected
00:00:15.500 [INFO] [FreeAuraMilestones.Step: 04] [QA_STEP] FreeAura | Machine off
00:00:20.000 [INFO] [FreeAuraMilestones.Step: 05] [QA_STEP] FreeAura | Scorecard
";

        let parsed = parse_stc_log_content("STCClient_2026-12-23_23-59-40.log", stc_content, 2026);
        assert_eq!(parsed.app_version.as_deref(), Some("2.4.9-rc1"));
        // Privacy check: user/server INFO line must NOT be exported
        assert!(!parsed.filtered_lines.iter().any(|l| l.contains("secret@example.com")));
        assert_eq!(parsed.error_count, 1);

        let report = build_repro_report(
            FREEAURA_PKG,
            "STCLog",
            &parsed.start_ts,
            &parsed.end_ts,
            &parsed.duration_str,
            parsed.app_version.clone(),
            "STCLogs",
            parsed.events,
        );

        assert_eq!(report.steps.len(), 6);
        assert_eq!(report.steps[0].ts, "12-23 23:59:50.000");
        assert_eq!(report.steps[2].ts, "12-24 00:00:05.500");
        assert_eq!(report.steps[2].delta_str, "+10.0s");
        assert_eq!(report.steps[3].is_error, true);
        assert!(report.markdown.contains("**App Version:** 2.4.9-rc1"));
    }

    #[test]
    fn test_dedup_across_logcat_and_stc_logs() {
        let logcat_lines: Vec<String> = vec![
            "12-24 10:00:00.120  4321  4350 I Unity   : [FreeAuraMilestones.Step: 01] [QA_STEP] FreeAura | Open app".into(),
            "12-24 10:00:05.410  4321  4350 I Unity   : [FreeAuraMilestones.Step: 02] [QA_STEP] FreeAura | Machine on".into(),
        ];
        let stc_content = "\
10:00:00.000 [INFO] App Version: 3.1.0
10:00:00.100 [INFO] [FreeAuraMilestones.Step: 01] [QA_STEP] FreeAura | Open app
10:00:05.380 [INFO] [FreeAuraMilestones.Step: 02] [QA_STEP] FreeAura | Machine on
10:00:12.000 [INFO] [FreeAuraMilestones.Step: 03] [QA_STEP] FreeAura | Weld
";
        let (mut events, _) = parse_logcat_events(&logcat_lines, 2026, false);
        let stc = parse_stc_log_content("STCClient_2026-12-24_10-00-00.log", stc_content, 2026);
        events.extend(stc.events);

        let report = build_repro_report(
            FREEAURA_PKG,
            "4321",
            "12-24 10:00:00.100",
            "12-24 10:00:12.000",
            "12s",
            stc.app_version,
            "logcat + STCLogs",
            events,
        );
        let summaries: Vec<&str> = report.steps.iter().map(|s| s.summary.as_str()).collect();
        assert_eq!(
            summaries,
            vec![
                "FreeAura | Open app",
                "FreeAura | Machine on",
                "FreeAura | Weld",
            ]
        );
    }

    #[test]
    fn test_other_apps_preserve_existing_heuristics() {
        let lines: Vec<String> = vec![
            "12-24 11:00:00.000  999  999 I ActivityManager: START u0 {cmp=com.other.app/.Main}".into(),
            "12-24 11:00:02.000  999  999 I Unity   : SceneManager.LoadScene(Level1)".into(),
            "12-24 11:00:05.000  999  999 I Unity   : User clicked Play button".into(),
        ];
        let (events, is_milestone_mode) = parse_logcat_events(&lines, 2026, false);
        assert!(!is_milestone_mode);
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].category, "APP LIFECYCLE");
        assert_eq!(events[1].category, "SCENE");
        assert_eq!(events[2].category, "UI ACTION");
    }
}
