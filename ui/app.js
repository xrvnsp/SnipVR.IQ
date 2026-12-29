const APP_VERSION = "2.5.3";
const GITHUB_RELEASES_API = "https://api.github.com/repos/xrvnsp/SnipVR.IQ/releases/latest";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const { open, save } = window.__TAURI__.dialog;

function escapeHtml(val) {
  return String(val ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

// ============================================================
// Neo-Brutalist Themed Popup Dialog (Replaces Windows MessageBox)
// ============================================================
let _neoDialogQueue = Promise.resolve();

function _resolveNeoKind(title, kind, isConfirm) {
  if (isConfirm) return "confirm";
  const k = String(kind || "").toLowerCase();
  if (k === "error" || k === "warning" || k === "success") return k;
  const t = String(title || "").toLowerCase();
  if (t.includes("error") || t.includes("failed")) return "error";
  if (t.includes("warning")) return "warning";
  if (
    t.includes("complete") ||
    t.includes("installed") ||
    t.includes("saved") ||
    t.includes("copied") ||
    t.includes("enabled")
  ) {
    return "success";
  }
  return "info";
}

function _showNeoDialog({ text, title = "SnipVR.IQ", kind = "info", isConfirm = false, okLabel, cancelLabel }) {
  const run = () =>
    new Promise((resolve) => {
      const modal = document.getElementById("neo-dialog-modal");
      const backdrop = document.getElementById("neo-dialog-backdrop");
      const card = document.getElementById("neo-dialog-card");
      const badge = document.getElementById("neo-dialog-badge");
      const titleEl = document.getElementById("neo-dialog-title");
      const bodyEl = document.getElementById("neo-dialog-body");
      const okBtn = document.getElementById("neo-dialog-ok");
      const cancelBtn = document.getElementById("neo-dialog-cancel");
      const copyBtn = document.getElementById("neo-dialog-copy");

      if (!modal || !card || !okBtn) {
        resolve(isConfirm ? false : undefined);
        return;
      }

      const resolvedKind = _resolveNeoKind(title, kind, isConfirm);
      card.classList.remove("kind-info", "kind-success", "kind-warning", "kind-error", "kind-confirm");
      card.classList.add(`kind-${resolvedKind}`);

      const badgeMap = {
        info: "i INFO",
        success: "✓ DONE",
        warning: "! WARN",
        error: "✕ ERROR",
        confirm: "? CONFIRM",
      };
      badge.textContent = badgeMap[resolvedKind] || "i INFO";
      titleEl.textContent = title || "SnipVR.IQ";
      bodyEl.textContent = String(text ?? "");

      okBtn.className = "btn";
      const isDestructive =
        isConfirm &&
        /uninstall|clear|delete|remove/i.test(`${title} ${text}`);
      if (resolvedKind === "error" || isDestructive) {
        okBtn.classList.add("btn-coral");
      } else if (resolvedKind === "warning") {
        okBtn.classList.add("btn-orange");
      } else if (resolvedKind === "info") {
        okBtn.classList.add("btn-cyan");
      } else {
        okBtn.classList.add("btn-mint");
      }

      okBtn.textContent = okLabel || (isConfirm ? "Yes" : "OK");
      cancelBtn.textContent = cancelLabel || "No";
      cancelBtn.classList.toggle("hidden", !isConfirm);

      const showCopy = !isConfirm && (resolvedKind === "error" || resolvedKind === "warning");
      const defaultCopyLabel = resolvedKind === "error" ? "Copy Error" : "Copy Details";
      let copyResetTimer = null;
      if (copyBtn) {
        copyBtn.textContent = defaultCopyLabel;
        copyBtn.classList.toggle("hidden", !showCopy);
      }

      const onCopy = async () => {
        const payload = `[${title || "SnipVR.IQ"}]\n${String(text ?? "")}`;
        let copied = false;
        try {
          await invoke("cmd_copy_text", { text: payload });
          copied = true;
        } catch (_) {
          try {
            await navigator.clipboard.writeText(payload);
            copied = true;
          } catch (err) { console.warn("Non-fatal error:", err); }
        }
        if (copyBtn) {
          copyBtn.textContent = copied ? "✓ Copied!" : "Copy Failed";
          if (copyResetTimer) clearTimeout(copyResetTimer);
          copyResetTimer = setTimeout(() => {
            if (copyBtn) copyBtn.textContent = defaultCopyLabel;
          }, 1600);
        }
      };

      const finish = (val) => {
        if (copyResetTimer) clearTimeout(copyResetTimer);
        modal.classList.add("hidden");
        okBtn.removeEventListener("click", onOk);
        cancelBtn.removeEventListener("click", onCancel);
        if (copyBtn) copyBtn.removeEventListener("click", onCopy);
        backdrop.removeEventListener("click", onCancel);
        window.removeEventListener("keydown", onKey);
        resolve(isConfirm ? Boolean(val) : undefined);
      };

      const onOk = () => finish(true);
      const onCancel = () => finish(false);
      const onKey = (e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          finish(false);
        } else if (e.key === "Enter") {
          e.preventDefault();
          finish(true);
        }
      };

      okBtn.addEventListener("click", onOk);
      cancelBtn.addEventListener("click", onCancel);
      if (copyBtn && showCopy) copyBtn.addEventListener("click", onCopy);
      backdrop.addEventListener("click", onCancel);
      window.addEventListener("keydown", onKey);

      modal.classList.remove("hidden");
      setTimeout(() => okBtn.focus(), 10);
    });

  const next = _neoDialogQueue.then(run, run);
  _neoDialogQueue = next.catch(() => {});
  return next;
}

function message(text, opts = {}) {
  const o = typeof opts === "string" ? { title: opts } : opts || {};
  return _showNeoDialog({
    text,
    title: o.title || "SnipVR.IQ",
    kind: o.kind || "info",
    isConfirm: false,
    okLabel: o.okLabel || "OK",
  });
}

function ask(text, opts = {}) {
  const o = typeof opts === "string" ? { title: opts } : opts || {};
  return _showNeoDialog({
    text,
    title: o.title || "Confirm",
    kind: "confirm",
    isConfirm: true,
    okLabel: o.okLabel || "Yes",
    cancelLabel: o.cancelLabel || "No",
  });
}

const state = {
  exportDir: "",
  videos: [], // array of AnalysisResult
  selectedPath: null,
  questStatus: null,
  qaSessions: [],
  selectedSessionIdx: null,
  qaDateFilter: "ALL",
  devApps: [],
};

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

function formatReadableDateTime(year, month1, day, hour24, min) {
  const mName = MONTHS[Math.max(0, Math.min(11, Number(month1) - 1))] || "???";
  const d = String(Number(day)).padStart(2, "0");
  let h = Number(hour24);
  const ampm = h >= 12 ? "PM" : "AM";
  h = h % 12;
  if (h === 0) h = 12;
  const hh = String(h).padStart(2, "0");
  const mm = String(Number(min)).padStart(2, "0");
  return `${mName} ${d}, ${year} · ${hh}:${mm} ${ampm}`;
}

function formatQuestVideoDate(filename) {
  const m = String(filename || "").match(/(\d{4})(\d{2})(\d{2})-(\d{2})(\d{2})(\d{2})/);
  if (!m) return null;
  return formatReadableDateTime(m[1], m[2], m[3], m[4], m[5]);
}

function formatAndroidDate(ts) {
  const m = String(ts || "").match(/(\d{4})-(\d{2})-(\d{2})\s+(\d{2}):(\d{2})/);
  if (!m) return ts || "—";
  return formatReadableDateTime(m[1], m[2], m[3], m[4], m[5]);
}

function fmtTime(sec) {
  const s = Math.max(0, Number(sec) || 0);
  const m = Math.floor(s / 60);
  const rem = (s % 60).toFixed(2).padStart(5, "0");
  return `${String(m).padStart(2, "0")}:${rem}`;
}

function setFooter(msg) {
  document.getElementById("footer-status").textContent = msg;
}

function showProgress(label, pct, indeterminate = false) {
  const banner = document.getElementById("progress-banner");
  const fill = document.getElementById("progress-fill");
  banner.classList.remove("hidden");
  document.getElementById("progress-label").textContent = label;
  if (indeterminate) {
    fill.classList.add("indeterminate");
    fill.style.width = "100%";
  } else {
    fill.classList.remove("indeterminate");
    fill.style.width = `${Math.max(0, Math.min(100, pct))}%`;
  }
}

function hideProgress() {
  document.getElementById("progress-banner").classList.add("hidden");
}

// ------------------------------------------------------------
// Tabs (TRIM & EXPORT, QA, DEV) — Zero Log RAM outside QA Tab
// ------------------------------------------------------------
let activeTab = "trim";

async function clearQaLogsMemory() {
  if (state.qaSessions.length > 0 || state.selectedSessionIdx !== null) {
    state.qaSessions = [];
    state.selectedSessionIdx = null;
    const tbody = document.getElementById("qa-sessions-tbody");
    if (tbody) {
      tbody.innerHTML = `<tr class="empty-row"><td colspan="8">Click <strong>Pull Last App Run Logs</strong> to list coupled per-app sessions from start to end.</td></tr>`;
    }
    state.qaDateFilter = "ALL";
    const dateSel = document.getElementById("qa-date-filter");
    if (dateSel) dateSel.innerHTML = `<option value="ALL">All Dates</option>`;
    updateQaSelectedPill();
    const con = document.getElementById("qa-log-console");
    if (con) con.textContent = getRoleGreetingLine("qa") + ".";
    try {
      await invoke("cmd_qa_clear_cache");
    } catch (err) { console.warn("Non-fatal error:", err); }
  }
}

document.querySelectorAll(".tab-btn").forEach((btn) => {
  btn.addEventListener("click", async () => {
    const nextTab = btn.dataset.tab;
    if (activeTab === "qa" && nextTab !== "qa") {
      await clearQaLogsMemory();
    }
    activeTab = nextTab;

    document.querySelectorAll(".tab-btn").forEach((b) => b.classList.remove("active"));
    document.querySelectorAll(".tab-pane").forEach((p) => p.classList.remove("active"));
    btn.classList.add("active");
    document.getElementById(`tab-${nextTab}`).classList.add("active");

    if (nextTab === "qa" && state.questStatus?.connected && state.qaSessions.length === 0) {
      scanAppSessions();
    } else if (nextTab === "dev" && state.questStatus?.connected && state.devApps.length === 0) {
      refreshQuestApps();
    }
  });
});

// ------------------------------------------------------------
// Queue Rendering & Cut Preview
// ------------------------------------------------------------
function renderTable() {
  const tbody = document.getElementById("video-tbody");
  if (state.videos.length === 0) {
    tbody.innerHTML = `<tr class="empty-row"><td colspan="9">Drag &amp; drop <strong>.mp4</strong> videos/folders to auto-trim, or drop any <strong>.apk</strong> to install to Quest.</td></tr>`;
    updateTotals();
    clearPreview();
    return;
  }

  tbody.innerHTML = "";
  for (const v of state.videos) {
    const tr = document.createElement("tr");
    const hasWarn = v.has_metrics_overlay || v.has_audio_issue;
    if (hasWarn) tr.classList.add("warn-row");
    if (v.video_path === state.selectedPath) tr.classList.add("selected");

    tr.innerHTML = `
      <td title="${v.video_path}">${v.file_name}</td>
      <td>${fmtTime(v.duration)}</td>
      <td>${fmtTime(v.start_time)}</td>
      <td>${fmtTime(v.end_time)}</td>
      <td>${fmtTime(v.kept_duration)}</td>
      <td>${fmtTime(v.trimmed_duration)}</td>
      <td>${v.has_metrics_overlay ? "⚠ METRICS ON" : "Clean"}</td>
      <td>${v.audio_status}</td>
      <td>${v.status || "Ready to Export"}</td>
    `;
    tr.addEventListener("click", () => selectVideo(v.video_path));
    tbody.appendChild(tr);
  }
  updateTotals();
}

function updateTotals() {
  const orig = state.videos.reduce((a, v) => a + (v.duration || 0), 0);
  const kept = state.videos.reduce((a, v) => a + (v.kept_duration || 0), 0);
  const rem = Math.max(0, orig - kept);
  document.getElementById("totals-bar").textContent =
    `ORIGINAL: ${fmtTime(orig)}   |   TRIMMED TOTAL: ${fmtTime(kept)}   |   REMOVED: ${fmtTime(rem)}`;
}

function clearPreview() {
  document.getElementById("qa-warn-banner").classList.add("hidden");
  for (const id of ["start-thumb-img", "end-thumb-img"]) {
    const img = document.getElementById(id);
    img.src = "";
    img.classList.add("hidden");
    img.nextElementSibling.classList.remove("hidden");
  }
  document.getElementById("inp-start").value = "";
  document.getElementById("inp-end").value = "";
}

function selectVideo(path) {
  state.selectedPath = path;
  renderTable();
  const v = state.videos.find((x) => x.video_path === path);
  if (!v) return;

  const warns = [];
  if (v.has_metrics_overlay) warns.push("⚠ OVR Metrics overlay detected throughout video!");
  if (v.has_audio_issue) warns.push(`⚠ Audio issue: ${v.audio_status} (check headset mic/audio)`);
  const warnEl = document.getElementById("qa-warn-banner");
  if (warns.length) {
    warnEl.textContent = warns.join("\n");
    warnEl.classList.remove("hidden");
  } else {
    warnEl.classList.add("hidden");
  }

  setThumb("start-thumb-img", v.start_thumb_b64);
  setThumb("end-thumb-img", v.end_thumb_b64);
  document.getElementById("inp-start").value = v.start_time.toFixed(2);
  document.getElementById("inp-end").value = v.end_time.toFixed(2);
}

function setThumb(imgId, b64) {
  const img = document.getElementById(imgId);
  const ph = img.nextElementSibling;
  if (b64) {
    img.src = b64;
    img.classList.remove("hidden");
    ph.classList.add("hidden");
  } else {
    img.src = "";
    img.classList.add("hidden");
    ph.classList.remove("hidden");
  }
}

// Lightbox
function openLightbox(title, src) {
  if (!src) return;
  document.getElementById("lightbox-title").textContent = title;
  document.getElementById("lightbox-img").src = src;
  document.getElementById("lightbox").classList.remove("hidden");
}

document.getElementById("start-thumb-box").addEventListener("click", () => {
  const img = document.getElementById("start-thumb-img");
  if (!img.classList.contains("hidden")) openLightbox("Start Frame Preview", img.src);
});
document.getElementById("end-thumb-box").addEventListener("click", () => {
  const img = document.getElementById("end-thumb-img");
  if (!img.classList.contains("hidden")) openLightbox("End Frame Preview (Before Black Fade)", img.src);
});
document.getElementById("lightbox-close").addEventListener("click", () => {
  document.getElementById("lightbox").classList.add("hidden");
});
document.querySelector("#lightbox .modal-backdrop").addEventListener("click", () => {
  document.getElementById("lightbox").classList.add("hidden");
});

// ------------------------------------------------------------
// Enqueue & Auto-Analyze
// ------------------------------------------------------------
async function enqueueAndAnalyze(rawPaths, autoSelectFirst = true) {
  const expanded = await invoke("expand_video_paths", { paths: rawPaths });
  const fresh = expanded.filter((p) => !state.videos.some((v) => v.video_path === p));
  if (fresh.length === 0) return [];

  const results = [];
  for (let i = 0; i < fresh.length; i++) {
    const p = fresh[i];
    showProgress(`Analyzing (${i + 1}/${fresh.length})...`, (i / fresh.length) * 100);
    try {
      const res = await invoke("cmd_analyze_video", { videoPath: p });
      res.status = "Ready to Export";
      state.videos.push(res);
      results.push(res);
      if (autoSelectFirst && !state.selectedPath) {
        selectVideo(res.video_path);
      } else {
        renderTable();
      }
    } catch (err) {
      await message(`Failed to analyze ${p}:\n${err}`, { title: "Analysis Error", kind: "error" });
    }
  }
  hideProgress();

  if (results.length > 0) {
    if (!state.selectedPath) selectVideo(results[0].video_path);
    const metricsWarns = results.filter((r) => r.has_metrics_overlay).map((r) => r.file_name);
    const audioWarns = results.filter((r) => r.has_audio_issue).map((r) => `${r.file_name} (${r.audio_status})`);
    const warnParts = [];
    if (metricsWarns.length) warnParts.push(`⚠ OVR Metrics overlay:\n• ${metricsWarns.join("\n• ")}`);
    if (audioWarns.length) warnParts.push(`⚠ Audio issue:\n• ${audioWarns.join("\n• ")}`);
    setFooter(`Analyzed ${results.length} video(s). Click any preview image to enlarge.`);
    if (warnParts.length) {
      await message(`Finished analyzing ${results.length} video(s).\n\n${warnParts.join("\n\n")}`, {
        title: "Analysis Finished — QA Warnings",
        kind: "warning",
      });
    }
  }
  return results;
}

// ------------------------------------------------------------
// Trim & Export Actions
// ------------------------------------------------------------
document.getElementById("btn-add-files").addEventListener("click", async () => {
  const picked = await open({
    multiple: true,
    filters: [{ name: "Videos", extensions: ["mp4", "mov", "mkv", "avi"] }],
  });
  if (!picked) return;
  const arr = Array.isArray(picked) ? picked : [picked];
  await enqueueAndAnalyze(arr);
});

document.getElementById("btn-add-folder").addEventListener("click", async () => {
  const dir = await open({ directory: true });
  if (dir) await enqueueAndAnalyze([dir]);
});

document.getElementById("btn-clear").addEventListener("click", () => {
  state.videos = [];
  state.selectedPath = null;
  renderTable();
  setFooter("Queue cleared.");
});

document.getElementById("btn-change-dir").addEventListener("click", async () => {
  const dir = await open({ directory: true, defaultPath: state.exportDir });
  if (dir) {
    state.exportDir = dir;
    document.getElementById("export-dir-label").textContent = dir;
  }
});

document.getElementById("btn-open-dir").addEventListener("click", async () => {
  await invoke("open_folder", { path: state.exportDir });
});

document.getElementById("btn-apply-override").addEventListener("click", async () => {
  const v = state.videos.find((x) => x.video_path === state.selectedPath);
  if (!v) return;
  const s = parseFloat(document.getElementById("inp-start").value);
  const e = parseFloat(document.getElementById("inp-end").value);
  if (isNaN(s) || isNaN(e) || s < 0 || e <= s || e > v.duration + 0.5) return;

  v.start_time = Math.round(s * 100) / 100;
  v.end_time = Math.round(Math.min(e, v.duration) * 100) / 100;
  v.kept_duration = Math.max(0, v.end_time - v.start_time);
  v.trimmed_duration = Math.max(0, v.duration - v.kept_duration);
  v.status = "Adjusted";
  v.start_thumb_b64 = await invoke("cmd_get_frame_thumb", { videoPath: v.video_path, timeSec: v.start_time });
  v.end_thumb_b64 = await invoke("cmd_get_frame_thumb", { videoPath: v.video_path, timeSec: Math.max(0, v.end_time - 0.1) });
  selectVideo(v.video_path);
});

async function exportSingleVideo(v) {
  const baseName = v.file_name.replace(/\.[^.]+$/, "");
  const outPath = await save({
    title: `Save Trimmed Video As (${v.file_name})`,
    defaultPath: `${state.exportDir}\\${baseName}_trimmed.mp4`,
    filters: [{ name: "MP4 Video", extensions: ["mp4"] }],
  });
  if (!outPath) return false;

  v.status = "Exporting...";
  renderTable();
  showProgress(`Exporting ${baseName}_trimmed.mp4 — 0%`, 0);
  try {
    await invoke("cmd_trim_video", {
      inputPath: v.video_path,
      outputPath: outPath,
      startSec: v.start_time,
      endSec: v.end_time,
    });
    v.status = "Exported";
    renderTable();
    hideProgress();
    setFooter(`Saved to ${outPath}`);
    await message(`Saved trimmed video to:\n${outPath}`, { title: "Export Complete", kind: "info" });
    return true;
  } catch (err) {
    v.status = "Export Error";
    renderTable();
    hideProgress();
    await message(`Export failed:\n${err}`, { title: "Export Error", kind: "error" });
    return false;
  }
}

document.getElementById("btn-export-selected").addEventListener("click", async () => {
  const v = state.videos.find((x) => x.video_path === state.selectedPath);
  if (!v) {
    await message("Select a video in the list first.", { title: "Select a Video" });
    return;
  }
  await exportSingleVideo(v);
});

document.getElementById("btn-export-all").addEventListener("click", async () => {
  if (state.videos.length === 0) {
    await message("Add at least one video first.", { title: "No Videos" });
    return;
  }
  if (state.videos.length === 1) {
    await exportSingleVideo(state.videos[0]);
    return;
  }
  const askEach = await ask(
    "Choose a custom filename for each video?\n\nYes = Ask filename for each\nNo = Auto-name all in Export Folder",
    { title: "Export Filenames" }
  );
  let exported = 0;
  for (const v of state.videos) {
    if (askEach) {
      if (await exportSingleVideo(v)) exported++;
    } else {
      const baseName = v.file_name.replace(/\.[^.]+$/, "");
      const outPath = `${state.exportDir}\\${baseName}_trimmed.mp4`;
      v.status = "Exporting...";
      renderTable();
      showProgress(`Exporting ${baseName}_trimmed.mp4...`, 0);
      try {
        await invoke("cmd_trim_video", {
          inputPath: v.video_path,
          outputPath: outPath,
          startSec: v.start_time,
          endSec: v.end_time,
        });
        v.status = "Exported";
        exported++;
      } catch (err) {
        v.status = "Export Error";
      }
      renderTable();
    }
  }
  hideProgress();
  if (!askEach && exported > 0) {
    await message(`Exported ${exported} video(s) to:\n${state.exportDir}`, { title: "Export Complete" });
  }
});

// ------------------------------------------------------------
// Quest Live Status (USB / Wi-Fi, Battery %, Free Storage GB)
// ------------------------------------------------------------
async function refreshQuestStatus() {
  const info = await invoke("cmd_quest_status");
  state.questStatus = info;
  const lbl = document.getElementById("quest-status-text");
  const btnLatest = document.getElementById("btn-pull-latest");
  const btnShot = document.getElementById("btn-copy-shot");
  const btnDirect = document.getElementById("btn-direct-save");

  if (info.connected) {
    const mode = info.is_wireless ? "Wi-Fi" : "USB";
    const parts = [`● Quest (${mode})`];
    if (info.battery_pct !== null && info.battery_pct !== undefined) {
      parts.push(`🔋 ${info.battery_pct}%`);
    }
    if (info.free_storage_gb !== null && info.free_storage_gb !== undefined) {
      parts.push(`💾 ${Number(info.free_storage_gb).toFixed(1)} GB free`);
    }
    if (info.latest_video) {
      parts.push(`Last (${info.total_videos}): ${info.latest_video}`);
    } else {
      parts.push("Videos: 0");
    }
    const text = parts.join("  |  ");
    lbl.textContent = text;
    lbl.title = text;
    lbl.classList.add("connected");
    btnLatest.disabled = !info.latest_video;
    btnDirect.disabled = !info.latest_video;
    btnShot.disabled = false;
  } else {
    const text = "○ Quest Offline (connect USB or Wireless ADB)";
    lbl.textContent = text;
    lbl.title = text;
    lbl.classList.remove("connected");
    btnLatest.disabled = true;
    btnDirect.disabled = true;
    btnShot.disabled = true;
  }
}

document.getElementById("btn-refresh-quest").addEventListener("click", refreshQuestStatus);

document.getElementById("btn-pull-latest").addEventListener("click", async () => {
  if (!state.questStatus?.latest_video) return;
  showProgress(`Loading latest video: ${state.questStatus.latest_video}...`, 30);
  try {
    const paths = await invoke("cmd_pull_quest_videos_temp", { filenames: [state.questStatus.latest_video] });
    hideProgress();
    if (paths.length) await enqueueAndAnalyze(paths);
  } catch (err) {
    hideProgress();
    await message(String(err), { title: "Quest Connection Error", kind: "warning" });
  }
});

document.getElementById("btn-copy-shot").addEventListener("click", async () => {
  showProgress("Pulling latest Quest screenshot to clipboard...", 50);
  try {
    const fname = await invoke("cmd_copy_latest_screenshot");
    hideProgress();
    setFooter(`Copied ${fname} to clipboard — press Ctrl+V to paste!`);
    await message(`Latest Quest screenshot copied to clipboard:\n${fname}\n\nPress Ctrl+V to paste anywhere!`, {
      title: "Screenshot Copied",
    });
  } catch (err) {
    hideProgress();
    await message(String(err), { title: "Copy Screenshot Failed", kind: "warning" });
  }
});

document.getElementById("btn-direct-save").addEventListener("click", async () => {
  if (!state.questStatus?.latest_video) return;
  showProgress(`Direct Pull: Loading ${state.questStatus.latest_video}...`, 20);
  try {
    const paths = await invoke("cmd_pull_quest_videos_temp", { filenames: [state.questStatus.latest_video] });
    if (!paths.length) {
      hideProgress();
      return;
    }
    const analyzed = await enqueueAndAnalyze(paths, true);
    if (analyzed.length) {
      selectVideo(analyzed[0].video_path);
      await exportSingleVideo(analyzed[0]);
    }
  } catch (err) {
    hideProgress();
    await message(String(err), { title: "Direct Pull & Save Failed", kind: "warning" });
  }
});

// Browse Quest Modal (no copy until user picks)
let questModalItems = [];
document.getElementById("btn-browse-quest").addEventListener("click", async () => {
  showProgress("Listing Quest Oculus > VideoShots (no files copied)...", 40);
  try {
    questModalItems = await invoke("cmd_list_quest_videos");
    hideProgress();
    if (!questModalItems.length) {
      await message("No .mp4 videos found in /sdcard/Oculus/VideoShots.", { title: "Quest VideoShots" });
      return;
    }
    const listEl = document.getElementById("quest-video-list");
    listEl.innerHTML = "";
    questModalItems.forEach((it, i) => {
      const row = document.createElement("label");
      row.className = "quest-item";
      const readable = formatQuestVideoDate(it.name);
      row.innerHTML = `
        <input type="checkbox" value="${it.name}" ${i === 0 ? "checked" : ""} />
        <div class="quest-item-meta">
          <div class="quest-item-date">${readable ? `${readable} <span class="muted">(${it.size})</span>` : `${it.name} <span class="muted">(${it.size})</span>`}</div>
          ${readable ? `<div class="quest-item-sub">${it.name}</div>` : ""}
        </div>
        ${i === 0 ? '<span class="tag-latest">[LATEST]</span>' : ""}
      `;
      listEl.appendChild(row);
    });
    document.getElementById("quest-modal").classList.remove("hidden");
  } catch (err) {
    hideProgress();
    await message(String(err), { title: "Quest Connection", kind: "warning" });
  }
});

document.getElementById("btn-qm-cancel").addEventListener("click", () => {
  document.getElementById("quest-modal").classList.add("hidden");
});
document.querySelector("#quest-modal .modal-backdrop").addEventListener("click", () => {
  document.getElementById("quest-modal").classList.add("hidden");
});
document.getElementById("btn-qm-latest").addEventListener("click", async () => {
  document.getElementById("quest-modal").classList.add("hidden");
  if (!questModalItems.length) return;
  showProgress(`Loading ${questModalItems[0].name} (temp only)...`, 40);
  const paths = await invoke("cmd_pull_quest_videos_temp", { filenames: [questModalItems[0].name] });
  hideProgress();
  if (paths.length) await enqueueAndAnalyze(paths);
});
document.getElementById("btn-qm-load").addEventListener("click", async () => {
  const checked = Array.from(document.querySelectorAll("#quest-video-list input:checked")).map((c) => c.value);
  document.getElementById("quest-modal").classList.add("hidden");
  if (!checked.length) return;
  showProgress(`Loading ${checked.length} video(s) from Quest (temp only)...`, 40);
  const paths = await invoke("cmd_pull_quest_videos_temp", { filenames: checked });
  hideProgress();
  if (paths.length) await enqueueAndAnalyze(paths);
});

// ------------------------------------------------------------
// QA TAB (Sharmila's QA Tools + App Run Sessions Picker)
// ------------------------------------------------------------
function setQaStatus(msg) {
  _qaStatusIsIdleGreeting = false;
  document.getElementById("qa-status-label").textContent = msg;
}

function appendQaConsole(msg) {
  const el = document.getElementById("qa-log-console");
  el.textContent += "\n" + msg;
  el.scrollTop = el.scrollHeight;
}

document.getElementById("btn-qa-open").addEventListener("click", async () => {
  try {
    const opened = await invoke("cmd_open_qa_folder", { exportDir: state.exportDir });
    setFooter(`Opened QA folder: ${opened}`);
  } catch (err) {
    await message(String(err), { title: "Open QA Folder Error", kind: "warning" });
  }
});

document.getElementById("btn-qa-shots").addEventListener("click", async () => {
  setQaStatus("Pulling today's screenshots...");
  try {
    const pulled = await invoke("cmd_qa_pull_todays_media", { mediaType: "screenshots", exportDir: state.exportDir });
    if (pulled.length) {
      setQaStatus(`Pulled ${pulled.length} screenshot(s) from today`);
      appendQaConsole(`\n=== Pulled ${pulled.length} screenshot(s) ===\n` + pulled.join("\n"));
      await message(`Pulled ${pulled.length} screenshot(s) from today!`, { title: "QA Screenshots" });
    } else {
      setQaStatus("No screenshots found for today");
      await message("No screenshots from today were found in /sdcard/Oculus/Screenshots.", { title: "QA Screenshots" });
    }
  } catch (err) {
    setQaStatus("Quest Connection Error");
    await message(String(err), { title: "QA Screenshots Error", kind: "warning" });
  }
});


// ------------------------------------------------------------
// QA Video Compression (<49 MB, 2-Pass FFmpeg libx264)
// ------------------------------------------------------------
async function compressVideosUnder49MB(videoPaths) {
  if (!videoPaths || !videoPaths.length) return [];
  const summaryLines = [];
  const outputPaths = [];

  for (let i = 0; i < videoPaths.length; i++) {
    const vp = videoPaths[i];
    const fname = vp.split(/[\\/]/).pop();
    showProgress(`Compressing (${i + 1}/${videoPaths.length}): ${fname}...`, 0);
    setQaStatus(`Compressing ${fname} (<49 MB)...`);
    try {
      const res = await invoke("cmd_compress_video_49mb", { inputPath: vp, exportDir: state.exportDir, targetMb: 49.0 });
      if (res.skipped) {
        const line = `• ${fname}: already ${res.original_mb.toFixed(1)} MB (skipped)`;
        summaryLines.push(line);
        appendQaConsole(`[COMPRESS <49MB] ${line}`);
        outputPaths.push(res.input_path);
      } else {
        const scaleNote = res.resolution_scaled ? " [scaled]" : "";
        const line = `• ${fname}: ${res.original_mb.toFixed(1)} MB -> ${res.compressed_mb.toFixed(1)} MB${scaleNote}`;
        summaryLines.push(line);
        appendQaConsole(`[COMPRESS <49MB] ${line}\n  Saved: ${res.output_path}`);
        outputPaths.push(res.output_path);
      }
    } catch (err) {
      const line = `• ${fname}: FAILED (${err})`;
      summaryLines.push(line);
      appendQaConsole(`[COMPRESS ERROR] ${line}`);
    }
  }

  hideProgress();
  setQaStatus(`Compressed ${videoPaths.length} video(s) for <49 MB upload`);
  setFooter(`Finished <49 MB compression for ${videoPaths.length} video(s).`);
  await message(`Video Compression (<49 MB) Complete:\n\n${summaryLines.join("\n")}`, {
    title: "QA Video Compression (<49 MB)",
    kind: "info",
  });
  return outputPaths;
}

document.getElementById("btn-qa-compress").addEventListener("click", async () => {
  const today = new Date().toISOString().slice(0, 10);
  const picked = await open({
    multiple: true,
    defaultPath: `${state.exportDir}\\QA\\${today}\\Videos`,
    filters: [{ name: "Videos", extensions: ["mp4", "mov", "mkv", "avi"] }],
  });
  if (!picked) return;
  const arr = Array.isArray(picked) ? picked : [picked];
  await compressVideosUnder49MB(arr);
});

document.getElementById("btn-qa-vids").addEventListener("click", async () => {
  setQaStatus("Pulling today's videos...");
  try {
    const pulled = await invoke("cmd_qa_pull_todays_media", { mediaType: "videos", exportDir: state.exportDir });
    if (pulled.length) {
      setQaStatus(`Pulled ${pulled.length} video(s) from today`);
      appendQaConsole(`\n=== Pulled ${pulled.length} video(s) ===\n` + pulled.join("\n"));
      if (document.getElementById("chk-qa-auto-compress")?.checked) {
        await compressVideosUnder49MB(pulled);
      }
      const loadNow = await ask(`Pulled ${pulled.length} video(s) from today.\n\nLoad them into Trim & Export now?`, {
        title: "QA Videos Pulled",
      });
      if (loadNow) {
        document.querySelector('.tab-btn[data-tab="trim"]').click();
        await enqueueAndAnalyze(pulled);
      }
    } else {
      setQaStatus("No videos found for today");
      await message("No videos from today were found in /sdcard/Oculus/VideoShots.", { title: "QA Videos" });
    }
  } catch (err) {
    setQaStatus("Quest Connection Error");
    await message(String(err), { title: "QA Videos Error", kind: "warning" });
  }
});

function extractSessionDateKey(s) {
  const raw = String(s?.start_ts || s?.end_ts || "");
  const m = raw.match(/^(\d{2}-\d{2})/);
  return m ? m[1] : "Unknown";
}

function formatDateKeyLabel(mmdd, count) {
  if (mmdd === "Unknown") return `Unknown (${count})`;
  const [mm, dd] = mmdd.split("-").map(Number);
  const mName = MONTHS[(mm || 1) - 1] || mmdd;
  const now = new Date();
  const todayKey = `${String(now.getMonth() + 1).padStart(2, "0")}-${String(now.getDate()).padStart(2, "0")}`;
  const tag = mmdd === todayKey ? " · Today" : "";
  return `${mName} ${String(dd).padStart(2, "0")} (${mmdd})${tag} [${count}]`;
}

function populateQaDateFilter() {
  const sel = document.getElementById("qa-date-filter");
  if (!sel) return;
  const counts = new Map();
  state.qaSessions.forEach((s) => {
    const dk = extractSessionDateKey(s);
    counts.set(dk, (counts.get(dk) || 0) + 1);
  });
  const sortedDates = Array.from(counts.keys()).sort((a, b) => b.localeCompare(a));
  const prev = state.qaDateFilter;
  sel.innerHTML = `<option value="ALL">All Dates [${state.qaSessions.length}]</option>`;
  sortedDates.forEach((dk) => {
    const opt = document.createElement("option");
    opt.value = dk;
    opt.textContent = formatDateKeyLabel(dk, counts.get(dk));
    sel.appendChild(opt);
  });
  if (prev !== "ALL" && counts.has(prev)) {
    sel.value = prev;
  } else {
    state.qaDateFilter = "ALL";
    sel.value = "ALL";
  }
}

function updateQaSelectedPill() {
  const pill = document.getElementById("qa-selected-pill");
  if (!pill) return;
  const s = state.selectedSessionIdx !== null ? state.qaSessions[state.selectedSessionIdx] : null;
  if (!s) {
    pill.textContent = "No app log selected";
    pill.classList.add("empty");
    pill.title = "";
  } else {
    const label = `✓ SELECTED: ${s.package} (${s.start_ts} → ${s.end_ts})`;
    pill.textContent = label;
    pill.title = label;
    pill.classList.remove("empty");
  }
}

function updateQaModeHeader() {
  const couple = Boolean(document.getElementById("chk-qa-couple")?.checked);
  const th = document.getElementById("qa-pkg-col-header");
  if (th) {
    th.textContent = couple ? "App Package (Coupled Start → End)" : "App Package (Session-wise)";
  }
}

async function scanAppSessions() {
  const includeSys = document.getElementById("chk-show-sys").checked;
  const couple = Boolean(document.getElementById("chk-qa-couple")?.checked);
  updateQaModeHeader();
  setQaStatus("Scanning Quest logcat for app sessions...");
  try {
    const resp = await invoke("cmd_qa_scan_sessions", {
      includeSystem: includeSys,
      coupleSessions: couple,
    });
    state.qaSessions = resp.sessions || [];
    state.selectedSessionIdx = null;
    state.qaDateFilter = "ALL";
    populateQaDateFilter();
    renderQaSessions();
    const modeLbl = couple ? "coupled" : "session-wise";
    setQaStatus(`Found ${state.qaSessions.length} ${modeLbl} app session(s) from ${resp.total_buffer_lines.toLocaleString()} buffer lines`);
  } catch (err) {
    setQaStatus("Quest Connection Error");
    await message(String(err), { title: "QA Logs Error", kind: "warning" });
  }
}

function renderQaSessions() {
  const tbody = document.getElementById("qa-sessions-tbody");
  if (!state.qaSessions.length) {
    tbody.innerHTML = `<tr class="empty-row"><td colspan="8">No app sessions found. Try checking <strong>Show system apps</strong> or click <strong>Save Full Device Log</strong>.</td></tr>`;
    updateQaSelectedPill();
    return;
  }

  const visible = [];
  state.qaSessions.forEach((s, idx) => {
    if (state.qaDateFilter === "ALL" || extractSessionDateKey(s) === state.qaDateFilter) {
      visible.push({ s, idx });
    }
  });

  if (!visible.length) {
    tbody.innerHTML = `<tr class="empty-row"><td colspan="8">No app sessions for selected date (${escapeHtml(state.qaDateFilter)}). Switch Date filter to <strong>All Dates</strong>.</td></tr>`;
    state.selectedSessionIdx = null;
    updateQaSelectedPill();
    return;
  }

  // If current selection is not in the filtered date, select the first visible row
  if (state.selectedSessionIdx === null || !visible.some((v) => v.idx === state.selectedSessionIdx)) {
    state.selectedSessionIdx = visible[0].idx;
  }

  tbody.innerHTML = "";
  visible.forEach(({ s, idx }) => {
    const isSel = idx === state.selectedSessionIdx;
    const tr = document.createElement("tr");
    if (s.error_count > 0) tr.classList.add("warn-row");
    else if (s.is_skillveri) tr.classList.add("skillveri-row");
    if (isSel) tr.classList.add("selected");
    const errCell = s.error_count > 0 ? `<span class="qa-err-pill">${s.error_count}</span>` : "0";
    tr.innerHTML = `
      <td><span class="qa-sel-badge">${isSel ? "✓ ACTIVE" : "SELECT"}</span></td>
      <td>${s.package}</td>
      <td>${s.start_ts}</td>
      <td>${s.end_ts}</td>
      <td>${s.duration_str}</td>
      <td>${s.pid}</td>
      <td>${s.line_count}</td>
      <td>${errCell}</td>
    `;
    tr.addEventListener("click", () => selectQaSession(idx));
    tbody.appendChild(tr);
  });

  updateQaSelectedPill();
  const selSess = state.qaSessions[state.selectedSessionIdx];
  if (selSess) {
    const el = document.getElementById("qa-log-console");
    el.textContent =
      `=== ${selSess.package} (PID ${selSess.pid}) | ${selSess.start_ts} -> ${selSess.end_ts} (${selSess.duration_str}) | ${selSess.line_count} lines | ${selSess.error_count} errors ===\n\n` +
      selSess.lines.slice(-400).join("\n");
    el.scrollTop = el.scrollHeight;
  }
}

function selectQaSession(idx) {
  state.selectedSessionIdx = idx;
  renderQaSessions();
}

document.getElementById("qa-date-filter")?.addEventListener("change", (e) => {
  state.qaDateFilter = e.target.value || "ALL";
  renderQaSessions();
});

document.getElementById("btn-qa-logs").addEventListener("click", scanAppSessions);
document.getElementById("chk-show-sys").addEventListener("change", () => {
  if (state.qaSessions.length > 0) scanAppSessions();
});

const chkCouple = document.getElementById("chk-qa-couple");
if (chkCouple) {
  chkCouple.checked = localStorage.getItem("snipvr_qa_couple_sessions") === "1";
  updateQaModeHeader();
  chkCouple.addEventListener("change", () => {
    localStorage.setItem("snipvr_qa_couple_sessions", chkCouple.checked ? "1" : "0");
    updateQaModeHeader();
    if (state.qaSessions.length > 0 || state.questStatus?.connected) {
      scanAppSessions();
    }
  });
}


// ------------------------------------------------------------
// Single-Track Dual-Handle App Log Trimmer (Live MB Estimate -> QA Folder)
// ------------------------------------------------------------
let currentTrimInfo = null;
let trimStartPct = 0;
let trimEndPct = 100;

function fmtBytesMB(bytes) {
  const mb = Number(bytes || 0) / (1024 * 1024);
  if (mb < 0.01 && bytes > 0) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${mb.toFixed(2)} MB`;
}

function updateLogTrimPreview() {
  if (!currentTrimInfo || !currentTrimInfo.points.length) return;
  const sVal = Math.max(0, Math.min(100, Math.round(trimStartPct)));
  const eVal = Math.max(sVal, Math.min(100, Math.round(trimEndPct)));

  const pts = currentTrimInfo.points;
  const pStart = pts[Math.min(sVal, pts.length - 1)];
  const pEnd = pts[Math.min(eVal, pts.length - 1)];

  const startBytesBefore = sVal === 0 ? 0 : pts[Math.max(0, sVal - 1)].cum_bytes;
  const keptBytes = Math.max(0, pEnd.cum_bytes - startBytesBefore);
  const savedBytes = Math.max(0, currentTrimInfo.total_bytes - keptBytes);
  const keptLines = Math.max(1, pEnd.index - pStart.index + 1);

  const sTs = pStart.ts || currentTrimInfo.start_ts;
  const eTs = pEnd.ts || currentTrimInfo.end_ts;

  document.getElementById("lt-start-ts").textContent = sTs;
  document.getElementById("lt-end-ts").textContent = eTs;
  document.getElementById("lt-window-pill").textContent = `${sTs}  →  ${eTs}`;
  document.getElementById("lt-est-mb").textContent = fmtBytesMB(keptBytes);
  document.getElementById("lt-saved-mb").textContent = fmtBytesMB(savedBytes);
  document.getElementById("lt-kept-lines").textContent = `${keptLines.toLocaleString()} / ${currentTrimInfo.total_lines.toLocaleString()}`;

  document.getElementById("lt-handle-start").style.left = `${sVal}%`;
  document.getElementById("lt-handle-end").style.left = `${eVal}%`;
  const fill = document.getElementById("lt-visual-fill");
  fill.style.left = `${sVal}%`;
  fill.style.width = `${Math.max(0, eVal - sVal)}%`;
}

(function initSingleTrackLogTrimmer() {
  const track = document.getElementById("lt-dual-track");
  const hStart = document.getElementById("lt-handle-start");
  const hEnd = document.getElementById("lt-handle-end");
  if (!track || !hStart || !hEnd) return;

  let activeHandle = null; // "start" | "end"

  function pctFromClientX(clientX) {
    const rect = track.getBoundingClientRect();
    if (rect.width <= 0) return 0;
    return Math.max(0, Math.min(100, ((clientX - rect.left) / rect.width) * 100));
  }

  function applyDrag(clientX) {
    const pct = pctFromClientX(clientX);
    if (activeHandle === "start") {
      trimStartPct = Math.min(pct, trimEndPct);
    } else if (activeHandle === "end") {
      trimEndPct = Math.max(pct, trimStartPct);
    }
    updateLogTrimPreview();
  }

  hStart.addEventListener("pointerdown", (e) => {
    e.stopPropagation();
    activeHandle = "start";
    hStart.classList.add("active");
    hStart.setPointerCapture(e.pointerId);
  });

  hEnd.addEventListener("pointerdown", (e) => {
    e.stopPropagation();
    activeHandle = "end";
    hEnd.classList.add("active");
    hEnd.setPointerCapture(e.pointerId);
  });

  track.addEventListener("pointerdown", (e) => {
    const pct = pctFromClientX(e.clientX);
    const distStart = Math.abs(pct - trimStartPct);
    const distEnd = Math.abs(pct - trimEndPct);
    activeHandle = distStart <= distEnd ? "start" : "end";
    (activeHandle === "start" ? hStart : hEnd).classList.add("active");
    track.setPointerCapture(e.pointerId);
    applyDrag(e.clientX);
  });

  window.addEventListener("pointermove", (e) => {
    if (!activeHandle) return;
    applyDrag(e.clientX);
  });

  window.addEventListener("pointerup", () => {
    if (!activeHandle) return;
    hStart.classList.remove("active");
    hEnd.classList.remove("active");
    activeHandle = null;
  });
})();

document.getElementById("btn-qa-trim-logs").addEventListener("click", async () => {
  if (state.selectedSessionIdx === null || !state.qaSessions[state.selectedSessionIdx]) {
    await message("Click 'Pull Last App Run Logs' first and select an app session row.", { title: "Select a Session" });
    return;
  }
  try {
    currentTrimInfo = await invoke("cmd_qa_get_session_trim_info", { sessionIndex: state.selectedSessionIdx });
    document.getElementById("lt-pkg-badge").textContent = `(${currentTrimInfo.package})`;
    document.getElementById("lt-summary-top").textContent =
      `Total Duration: ${currentTrimInfo.duration_str}  |  Window: ${currentTrimInfo.start_ts} -> ${currentTrimInfo.end_ts}  |  Full Size: ${fmtBytesMB(currentTrimInfo.total_bytes)}`;
    trimStartPct = 0;
    trimEndPct = 100;
    updateLogTrimPreview();
    document.getElementById("log-trim-modal").classList.remove("hidden");
  } catch (err) {
    await message(String(err), { title: "Trim App Logs Error", kind: "warning" });
  }
});

document.getElementById("btn-lt-cancel").addEventListener("click", () => {
  document.getElementById("log-trim-modal").classList.add("hidden");
});
document.querySelector("#log-trim-modal .modal-backdrop").addEventListener("click", () => {
  document.getElementById("log-trim-modal").classList.add("hidden");
});

document.getElementById("btn-lt-save").addEventListener("click", async () => {
  if (!currentTrimInfo) return;
  const sVal = Math.max(0, Math.min(100, Math.round(trimStartPct)));
  const eVal = Math.max(sVal, Math.min(100, Math.round(trimEndPct)));
  const pts = currentTrimInfo.points;
  const startIdx = pts[Math.min(sVal, pts.length - 1)].index;
  const endIdx = pts[Math.min(eVal, pts.length - 1)].index;
  document.getElementById("log-trim-modal").classList.add("hidden");
  try {
    const res = await invoke("cmd_qa_save_trimmed_session", {
      sessionIndex: state.selectedSessionIdx,
      startIdx,
      endIdx,
      exportDir: state.exportDir,
    });
    setQaStatus(`Saved trimmed log (${res.saved_mb.toFixed(2)} MB) to QA folder`);
    appendQaConsole(`\n[TRIMMED LOG SAVED] ${res.line_count.toLocaleString()} lines (${res.saved_mb.toFixed(2)} MB vs ${res.original_mb.toFixed(2)} MB)\n  File: ${res.output_path}`);
    await message(
      `Trimmed log saved to QA folder!\n\nLines: ${res.line_count.toLocaleString()}\nSize: ${res.saved_mb.toFixed(2)} MB (from ${res.original_mb.toFixed(2)} MB)\nFile: ${res.output_path}`,
      { title: "Trimmed Log Saved (QA)", kind: "info" }
    );
  } catch (err) {
    await message(String(err), { title: "Save Trimmed Log Error", kind: "error" });
  }
});


// ------------------------------------------------------------
// QA Bug Repro Steps Timeline Extractor
// ------------------------------------------------------------
let currentReproReport = null;

document.getElementById("btn-qa-repro").addEventListener("click", async () => {
  if (state.selectedSessionIdx === null || !state.qaSessions[state.selectedSessionIdx]) {
    await message("Click 'Pull Last App Run Logs' first and select an app session row.", { title: "Select a Session" });
    return;
  }
  try {
    currentReproReport = await invoke("cmd_qa_extract_repro_steps", { sessionIndex: state.selectedSessionIdx });
    document.getElementById("repro-pkg-badge").textContent = `(${currentReproReport.package})`;
    const verPart = currentReproReport.app_version ? `  |  App v${currentReproReport.app_version}` : "";
    const srcPart = currentReproReport.source ? `  |  Source: ${currentReproReport.source}` : "";
    document.getElementById("repro-summary-top").textContent =
      `Session: ${currentReproReport.window} (${currentReproReport.duration_str})${verPart}${srcPart}  |  Steps: ${currentReproReport.steps.length}`;
    const listEl = document.getElementById("repro-steps-list");
    listEl.innerHTML = "";
    if (!currentReproReport.steps.length) {
      listEl.innerHTML = `<div class="repro-row"><div class="repro-msg">No high-signal milestone, lifecycle, scene, UI, or error events found in this session. Add <strong>Debug.Log("[QA_STEP] ...")</strong> in Unity for exact step-by-step trails.</div></div>`;
    } else {
      for (const st of currentReproReport.steps) {
        const row = document.createElement("div");
        row.className = `repro-row${st.is_error ? " err" : ""}`;
        const num = document.createElement("span");
        num.className = "repro-num";
        num.textContent = `${st.step_num}.`;
        const ts = document.createElement("span");
        ts.className = "repro-ts";
        ts.textContent = st.ts;
        const delta = document.createElement("span");
        delta.className = "repro-delta";
        delta.textContent = st.delta_str || "start";
        const cat = document.createElement("span");
        cat.className = "repro-cat";
        cat.textContent = st.category;
        const msg = document.createElement("span");
        msg.className = "repro-msg";
        msg.textContent = st.summary;
        row.append(num, ts, delta, cat, msg);
        listEl.appendChild(row);
      }
    }
    document.getElementById("repro-modal").classList.remove("hidden");
  } catch (err) {
    await message(String(err), { title: "Bug Repro Timeline Error", kind: "warning" });
  }
});

document.getElementById("btn-repro-copy").addEventListener("click", async () => {
  if (!currentReproReport) return;
  try {
    await navigator.clipboard.writeText(currentReproReport.markdown);
    setFooter("Copied Bug Repro Timeline to clipboard — paste into Jira/Cliq!");
    await message("Copied Bug Repro Timeline to clipboard! Press Ctrl+V to paste into your bug ticket.", {
      title: "Copied Repro Steps",
      kind: "info",
    });
  } catch (err) {
    await message(`Could not copy to clipboard: ${err}`, { title: "Copy Error", kind: "warning" });
  }
});

document.getElementById("btn-repro-save").addEventListener("click", async () => {
  if (!currentReproReport) return;
  try {
    const outPath = await invoke("cmd_qa_save_repro_steps", {
      package: currentReproReport.package,
      markdown: currentReproReport.markdown,
      exportDir: state.exportDir,
    });
    setQaStatus("Saved Bug Repro Timeline to QA folder");
    appendQaConsole(`\n[REPRO TIMELINE SAVED] ${outPath}`);
    await message(`Saved Bug Repro Timeline to QA folder:\n${outPath}`, { title: "Repro Timeline Saved", kind: "info" });
  } catch (err) {
    await message(String(err), { title: "Save Repro Error", kind: "error" });
  }
});

document.getElementById("btn-repro-close").addEventListener("click", () => {
  document.getElementById("repro-modal").classList.add("hidden");
});
document.querySelector("#repro-modal .modal-backdrop").addEventListener("click", () => {
  document.getElementById("repro-modal").classList.add("hidden");
});

document.getElementById("btn-qa-save-sess").addEventListener("click", async () => {
  if (state.selectedSessionIdx === null || !state.qaSessions[state.selectedSessionIdx]) {
    await message("Click 'Pull Last App Run Logs' first and select a session row.", { title: "Select a Session" });
    return;
  }
  try {
    const [count, outPath] = await invoke("cmd_qa_save_session", {
      sessionIndex: state.selectedSessionIdx,
      exportDir: state.exportDir,
    });
    setQaStatus(`Saved ${count.toLocaleString()} lines to QA/Logs`);
    appendQaConsole(`\n[SESSION LOG SAVED] ${outPath}`);
    await message(`Saved ${count.toLocaleString()} log line(s) to QA folder:\n${outPath}`, { title: "Session Log Saved" });
  } catch (err) {
    await message(String(err), { title: "Save Session Log Error", kind: "error" });
  }
});


// ------------------------------------------------------------
// QA Live Stream to Disk (adb logcat -> file, ~0 MB RAM)
// ------------------------------------------------------------
let liveLogTimer = null;
let liveLogActive = false;

function fmtMB(bytes) {
  return (Number(bytes || 0) / (1024 * 1024)).toFixed(2);
}

async function pollLiveLogStatus() {
  try {
    const st = await invoke("cmd_qa_live_log_status");
    liveLogActive = st.active;
    const btn = document.getElementById("btn-qa-live-log");
    if (st.active) {
      btn.textContent = "■ Stop Live Debug Log";
      btn.classList.add("btn-recording");
      setQaStatus(`● LIVE: ${st.lines.toLocaleString()} lines (${fmtMB(st.bytes)} MB)`);
    } else {
      btn.textContent = "● Start Live Debug Log";
      btn.classList.remove("btn-recording");
      if (liveLogTimer) {
        clearInterval(liveLogTimer);
        liveLogTimer = null;
      }
    }
  } catch (err) { console.warn("Non-fatal error:", err); }
}

document.getElementById("btn-qa-live-log").addEventListener("click", async () => {
  const btn = document.getElementById("btn-qa-live-log");
  if (!liveLogActive) {
    try {
      const outPath = await invoke("cmd_qa_start_live_log", { exportDir: state.exportDir });
      liveLogActive = true;
      btn.textContent = "■ Stop Live Debug Log";
      btn.classList.add("btn-recording");
      setQaStatus("● LIVE: Streaming debug logs to disk...");
      appendQaConsole(`\n=== LIVE DEBUG LOG STARTED (streaming straight to disk) ===\nFile: ${outPath}`);
      setFooter(`Live debug log streaming to ${outPath}`);
      if (liveLogTimer) clearInterval(liveLogTimer);
      liveLogTimer = setInterval(pollLiveLogStatus, 1000);
    } catch (err) {
      await message(String(err), { title: "Live Debug Log Error", kind: "warning" });
    }
  } else {
    try {
      const st = await invoke("cmd_qa_stop_live_log");
      liveLogActive = false;
      if (liveLogTimer) {
        clearInterval(liveLogTimer);
        liveLogTimer = null;
      }
      btn.textContent = "● Start Live Debug Log";
      btn.classList.remove("btn-recording");
      setQaStatus(`Saved live log: ${st.lines.toLocaleString()} lines (${fmtMB(st.bytes)} MB)`);
      appendQaConsole(`=== LIVE DEBUG LOG STOPPED: ${st.lines.toLocaleString()} lines (${fmtMB(st.bytes)} MB) ===\nSaved: ${st.output_path || ""}`);
      await message(
        `Live debug log saved!\n\nLines: ${st.lines.toLocaleString()}\nSize: ${fmtMB(st.bytes)} MB\nFile: ${st.output_path || ""}`,
        { title: "Live Debug Log Saved", kind: "info" }
      );
    } catch (err) {
      await message(String(err), { title: "Stop Live Log Error", kind: "warning" });
    }
  }
});

document.getElementById("btn-qa-save-full").addEventListener("click", async () => {
  try {
    const outPath = await invoke("cmd_qa_save_full_log", { exportDir: state.exportDir });
    setQaStatus("Saved full device logcat");
    await message(`Saved full device logcat to:\n${outPath}`, { title: "Full Log Saved" });
  } catch (err) {
    await message(String(err), { title: "Full Log Error", kind: "warning" });
  }
});

// ------------------------------------------------------------
// DEV TAB: Wireless ADB, APK Sideloader & Quest App Manager
// ------------------------------------------------------------
document.getElementById("btn-dev-wifi-on").addEventListener("click", async () => {
  showProgress("Enabling Wireless ADB (TCP/IP 5555) on Quest...", 100, true);
  try {
    const res = await invoke("cmd_enable_wireless_adb");
    hideProgress();
    setFooter(res);
    await refreshQuestStatus();
  checkForAppUpdates();
    await message(res, { title: "Wireless ADB Enabled", kind: "info" });
  } catch (err) {
    hideProgress();
    await message(String(err), { title: "Wireless ADB Error", kind: "warning" });
  }
});

document.getElementById("btn-dev-wifi-off").addEventListener("click", async () => {
  showProgress("Disconnecting Wireless ADB...", 100, true);
  try {
    const res = await invoke("cmd_disconnect_wireless_adb");
    hideProgress();
    setFooter(res);
    await refreshQuestStatus();
    await message(res, { title: "Wireless ADB", kind: "info" });
  } catch (err) {
    hideProgress();
    await message(String(err), { title: "Wireless ADB Error", kind: "warning" });
  }
});

async function refreshQuestApps() {
  const allApps = document.getElementById("chk-dev-all-apps").checked;
  const filterPrefix = allApps ? "" : "skillveri";
  showProgress("Listing installed apps on Meta Quest...", 100, true);
  try {
    state.devApps = await invoke("cmd_list_quest_apps", { filterPrefix });
    hideProgress();
    renderQuestApps();
    setFooter(`Loaded ${state.devApps.length} installed Quest app(s).`);
  } catch (err) {
    hideProgress();
    await message(String(err), { title: "Quest App Manager Error", kind: "warning" });
  }
}

function renderQuestApps() {
  const tbody = document.getElementById("dev-apps-tbody");
  if (!state.devApps.length) {
    const hint = document.getElementById("chk-dev-all-apps").checked
      ? "No 3rd-party apps found on Meta Quest."
      : "No matching *.skillveri.* apps found. Check <strong>Show all 3rd-party apps</strong> to list everything.";
    tbody.innerHTML = `<tr class="empty-row"><td colspan="4">${hint}</td></tr>`;
    return;
  }
  tbody.innerHTML = "";
  for (const app of state.devApps) {
    const tr = document.createElement("tr");
    if (app.package.toLowerCase().includes("skillveri")) tr.classList.add("skillveri-row");
    const latestPill = app.is_latest_installed ? '<span class="tag-latest-installed">LATEST INSTALLED</span>' : "";
    tr.innerHTML = `
      <td>${app.package}${latestPill}</td>
      <td>${formatAndroidDate(app.last_update_time)}</td>
      <td><span class="state-badge ${app.is_running ? "running" : "stopped"}">${app.is_running ? "RUNNING" : "STOPPED"}</span></td>
      <td>
        <div class="app-action-group">
          <button class="btn btn-xs btn-mint" data-act="launch">Launch</button>
          <button class="btn btn-xs btn-yellow" data-act="force-stop">Force Stop</button>
          <button class="btn btn-xs btn-orange" data-act="clear-data">Clear Data</button>
          <button class="btn btn-xs btn-coral" data-act="uninstall">Uninstall</button>
        </div>
      </td>
    `;
    tr.querySelectorAll("button[data-act]").forEach((btn) => {
      btn.addEventListener("click", (ev) => {
        ev.stopPropagation();
        runQuestAppAction(app.package, btn.dataset.act);
      });
    });
    tbody.appendChild(tr);
  }
}

async function runQuestAppAction(pkg, action) {
  if (action === "clear-data") {
    const ok = await ask(`Clear all app data & cached login/license state for:\n${pkg}?`, {
      title: "Confirm Clear Data",
    });
    if (!ok) return;
  } else if (action === "uninstall") {
    const ok = await ask(`Uninstall ${pkg} from Meta Quest?`, {
      title: "Confirm Uninstall",
    });
    if (!ok) return;
  }
  showProgress(`Running ${action} on ${pkg}...`, 100, true);
  try {
    const res = await invoke("cmd_quest_app_action", { package: pkg, action });
    hideProgress();
    setFooter(res);
    await refreshQuestApps();
    await message(res, { title: "Quest App Manager", kind: "info" });
  } catch (err) {
    hideProgress();
    await message(String(err), { title: "Quest App Manager Error", kind: "error" });
  }
}

document.getElementById("btn-dev-refresh-apps").addEventListener("click", refreshQuestApps);
document.getElementById("chk-dev-all-apps").addEventListener("change", refreshQuestApps);

// ------------------------------------------------------------
// APK + OBB Sideloader (Global Drag & Drop + Dev Tab Buttons)
// ------------------------------------------------------------
async function installPackages(paths) {
  if (!paths || !paths.length) return;
  const names = paths.map((p) => p.split(/[\\/]/).pop()).join(", ");
  showProgress(`Installing APK / pushing OBB to Meta Quest: ${names}...`, 100, true);
  setQaStatus(`Sideloading ${names}...`);
  try {
    const res = await invoke("cmd_install_packages", { paths });
    showProgress("✓ APK / OBB install complete!", 100, false);
    appendQaConsole(`\n[APK / OBB INSTALL]\n${res}`);
    setQaStatus("APK / OBB installed on Meta Quest");
    setFooter(res.split("\n")[0] || "APK / OBB installed");
    if (state.devApps.length > 0) {
      refreshQuestApps();
    }
    await message(res, { title: "APK / OBB Installed", kind: "success" });
  } catch (err) {
    hideProgress();
    appendQaConsole(`\n[APK / OBB INSTALL ERROR] ${err}`);
    setQaStatus("APK / OBB Install Failed");
    await message(`Failed to install:\n${err}`, { title: "Install Failed", kind: "error" });
  }
  hideProgress();
}

async function pickAndInstallApkOrObb() {
  const picked = await open({
    multiple: true,
    filters: [{ name: "Quest APK / OBB", extensions: ["apk", "obb"] }],
  });
  if (!picked) return;
  const arr = Array.isArray(picked) ? picked : [picked];
  await installPackages(arr);
}

async function pickAndInstallBuildFolder() {
  const picked = await open({ directory: true, title: "Select Build Folder (APK + OBB)" });
  if (!picked) return;
  await installPackages([picked]);
}

document.getElementById("btn-dev-apk").addEventListener("click", pickAndInstallApkOrObb);
const _apkDropZoneEl = document.getElementById("dev-apk-drop-zone");
if (_apkDropZoneEl) {
  _apkDropZoneEl.addEventListener("click", pickAndInstallApkOrObb);
  _apkDropZoneEl.addEventListener("keydown", (e) => {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      pickAndInstallApkOrObb();
    }
  });
}
document.getElementById("btn-dev-build-folder")?.addEventListener("click", pickAndInstallBuildFolder);

// ------------------------------------------------------------
// Bootstrap: Default Dir, Live Progress Events, Native Drag-and-Drop, Quest Poll
// ------------------------------------------------------------
let _lastDropStamp = 0;

function showDragHoverUI() {
  const dz = document.getElementById("drop-zone");
  const apkDz = document.getElementById("dev-apk-drop-zone");
  const overlay = document.getElementById("global-drag-overlay");
  const titleEl = document.getElementById("global-drag-title");
  const subEl = document.getElementById("global-drag-sub");
  if (dz) dz.classList.add("drag-over");
  if (apkDz) apkDz.classList.add("drag-over");
  if (overlay) {
    const isDevTab = document.getElementById("tab-dev")?.classList.contains("active");
    if (titleEl && subEl) {
      if (isDevTab) {
        titleEl.textContent = "DROP .APK, .OBB, OR BUILD FOLDER TO SIDELOAD";
        subEl.textContent = "Installs .apk, pushes .obb to /sdcard/Android/obb/<pkg>/ & auto-launches on Quest";
      } else {
        titleEl.textContent = "DROP VIDEOS, .APK, .OBB, OR BUILD FOLDER HERE";
        subEl.textContent = "Videos auto-queue for trimming · .apk / .obb / build folders sideload straight to Quest";
      }
    }
    overlay.classList.remove("hidden");
  }
}

function hideDragHoverUI() {
  const dz = document.getElementById("drop-zone");
  const apkDz = document.getElementById("dev-apk-drop-zone");
  const overlay = document.getElementById("global-drag-overlay");
  if (dz) dz.classList.remove("drag-over");
  if (apkDz) apkDz.classList.remove("drag-over");
  if (overlay) overlay.classList.add("hidden");
}

async function handleDroppedPaths(paths) {
  hideDragHoverUI();
  if (!Array.isArray(paths) || !paths.length) return;
  const now = Date.now();
  if (now - _lastDropStamp < 300) return;
  _lastDropStamp = now;

  const directInstallables = paths.filter((p) => {
    const low = String(p).toLowerCase();
    return low.endsWith(".apk") || low.endsWith(".obb");
  });
  const rest = paths.filter((p) => {
    const low = String(p).toLowerCase();
    return !low.endsWith(".apk") && !low.endsWith(".obb");
  });

  // Check if dropped folder(s) contain .apk/.obb files (e.g. Unity/Unreal Quest build folder)
  let hasFolderInstallables = false;
  if (rest.length) {
    try {
      hasFolderInstallables = await invoke("cmd_paths_have_installables", { paths: rest });
    } catch (err) { console.warn("Non-fatal error:", err); }
  }

  if (directInstallables.length || hasFolderInstallables) {
    await installPackages(hasFolderInstallables ? paths : directInstallables);
    if (!hasFolderInstallables && rest.length) {
      await enqueueAndAnalyze(rest);
    }
  } else if (rest.length) {
    await enqueueAndAnalyze(rest);
  }
}

async function initNativeDragAndDrop() {
  // Primary Tauri v2 API: getCurrentWebview().onDragDropEvent
  let boundWebviewApi = false;
  try {
    const getWebview =
      window.__TAURI__?.webview?.getCurrentWebview ||
      window.__TAURI__?.webviewWindow?.getCurrentWebviewWindow;
    if (typeof getWebview === "function") {
      const wv = getWebview();
      if (wv && typeof wv.onDragDropEvent === "function") {
        await wv.onDragDropEvent(async (ev) => {
          const p = ev?.payload;
          if (!p) return;
          if (p.type === "enter" || p.type === "over") {
            showDragHoverUI();
          } else if (p.type === "leave") {
            hideDragHoverUI();
          } else if (p.type === "drop") {
            await handleDroppedPaths(p.paths || []);
          }
        });
        boundWebviewApi = true;
      }
    }
  } catch (err) {
    console.warn("onDragDropEvent unavailable, falling back to event.listen:", err);
  }

  if (!boundWebviewApi) {
    await listen("tauri://drag-enter", () => showDragHoverUI());
    await listen("tauri://drag-over", () => showDragHoverUI());
    await listen("tauri://drag-leave", () => hideDragHoverUI());
    await listen("tauri://drag-drop", async (ev) => {
      await handleDroppedPaths(ev?.payload?.paths || []);
    });
  }
}

async function init() {
  try {
    state.exportDir = await invoke("get_default_export_dir");
    const label = document.getElementById("export-dir-label");
    if (label) label.textContent = state.exportDir;
  } catch (err) {
    console.warn("get_default_export_dir failed:", err);
  }

  try {
    await listen("progress", (ev) => {
      const { label, percent } = ev.payload;
      showProgress(label, percent);
    });
  } catch (err) {
    console.warn("progress listener failed:", err);
  }

  try {
    await initNativeDragAndDrop();
  } catch (err) {
    console.warn("drag-and-drop init failed:", err);
  }

  try {
    await refreshQuestStatus();
  } catch (err) { console.warn("Non-fatal error:", err); }
  setInterval(refreshQuestStatus, 8000);
}

// ------------------------------------------------------------
// 11 Neo-Brutalist Themes (Synthwave Brutal + 10 Eye-Pleasing Themes)
// ------------------------------------------------------------
const themeSelect = document.getElementById("theme-select");
const savedTheme = localStorage.getItem("snipvr_theme") || "synth-dark";
document.documentElement.setAttribute("data-theme", savedTheme);
if (themeSelect) {
  themeSelect.value = savedTheme;
  themeSelect.addEventListener("change", () => {
    const val = themeSelect.value;
    document.documentElement.setAttribute("data-theme", val);
    localStorage.setItem("snipvr_theme", val);
  });
}


// ------------------------------------------------------------
// Resizable Table & Cut Preview Splitter (Drag Sideways)
// ------------------------------------------------------------
(function initWorkspaceSplitter() {
  const splitter = document.getElementById("workspace-splitter");
  const preview = document.getElementById("preview-pane");
  const workspace = document.querySelector(".workspace");
  if (!splitter || !preview || !workspace) return;

  const savedWidth = Number(localStorage.getItem("snipvr_preview_width"));
  if (savedWidth >= 240 && savedWidth <= 900) {
    preview.style.width = `${savedWidth}px`;
  }

  let dragging = false;
  splitter.addEventListener("mousedown", (e) => {
    e.preventDefault();
    dragging = true;
    splitter.classList.add("dragging");
    document.body.style.cursor = "col-resize";
  });

  window.addEventListener("mousemove", (e) => {
    if (!dragging) return;
    const rect = workspace.getBoundingClientRect();
    const maxW = Math.floor(rect.width * 0.68);
    const desired = Math.max(240, Math.min(maxW, Math.round(rect.right - e.clientX)));
    preview.style.width = `${desired}px`;
  });

  window.addEventListener("mouseup", () => {
    if (!dragging) return;
    dragging = false;
    splitter.classList.remove("dragging");
    document.body.style.cursor = "";
    const w = parseInt(preview.style.width, 10);
    if (!isNaN(w)) localStorage.setItem("snipvr_preview_width", String(w));
  });
})();


// ------------------------------------------------------------
// Onboarding, User Profile (QA / DEV) & Live Time-of-Day Greeting
// ------------------------------------------------------------
const PROFILE_STORAGE_KEY = "snipvr_user_profile";
let userProfile = null; // { name: string, role: "qa" | "dev" }
let _obSelectedRole = "qa";
let _qaStatusIsIdleGreeting = true;

function getTimeGreeting() {
  const h = new Date().getHours();
  if (h >= 5 && h < 12) return "Good morning";
  if (h >= 12 && h < 17) return "Good afternoon";
  return "Good evening";
}

function getRoleGreetingLine(roleOverride) {
  const g = getTimeGreeting();
  const name = userProfile?.name || "there";
  const role = roleOverride || userProfile?.role || "qa";
  const suffix = role === "dev" ? "Dev Tools ready" : "QA Tools ready";
  return `${g}, ${name} — ${suffix}`;
}

function loadUserProfile() {
  try {
    const raw = localStorage.getItem(PROFILE_STORAGE_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    if (parsed && typeof parsed.name === "string" && parsed.name.trim()) {
      const role = parsed.role === "dev" ? "dev" : "qa";
      return { name: parsed.name.trim(), role };
    }
  } catch (err) { console.warn("Non-fatal error:", err); }
  return null;
}

function saveUserProfile(name, role) {
  userProfile = { name: name.trim(), role: role === "dev" ? "dev" : "qa" };
  localStorage.setItem(PROFILE_STORAGE_KEY, JSON.stringify(userProfile));
}

function updateProfileGreetingUI(updateConsoleIfEmpty = false) {
  const pill = document.getElementById("btn-user-profile");
  if (pill && userProfile) {
    const roleTag = userProfile.role.toUpperCase();
    pill.textContent = `${getTimeGreeting()}, ${userProfile.name} · ${roleTag} ✎`;
    pill.classList.remove("hidden");
  }
  const qaLbl = document.getElementById("qa-status-label");
  if (qaLbl && _qaStatusIsIdleGreeting && userProfile) {
    qaLbl.textContent = getRoleGreetingLine("qa");
  }
  if (updateConsoleIfEmpty && userProfile) {
    const con = document.getElementById("qa-log-console");
    if (con && (!state.qaSessions || state.qaSessions.length === 0)) {
      con.textContent = getRoleGreetingLine("qa") + ".";
    }
  }
}

function setObRoleSelection(role) {
  _obSelectedRole = role === "dev" ? "dev" : "qa";
  const qaCard = document.getElementById("ob-role-qa");
  const devCard = document.getElementById("ob-role-dev");
  if (qaCard) {
    const isQa = _obSelectedRole === "qa";
    qaCard.classList.toggle("active", isQa);
    const chk = qaCard.querySelector(".ob-role-check");
    if (chk) chk.textContent = isQa ? "✓ SELECTED" : "SELECT";
  }
  if (devCard) {
    const isDev = _obSelectedRole === "dev";
    devCard.classList.toggle("active", isDev);
    const chk = devCard.querySelector(".ob-role-check");
    if (chk) chk.textContent = isDev ? "✓ SELECTED" : "SELECT";
  }
}

function openOnboardingModal(allowCancel = false) {
  const modal = document.getElementById("onboarding-modal");
  const inp = document.getElementById("ob-name-input");
  const cancelBtn = document.getElementById("btn-ob-cancel");
  const titleEl = document.getElementById("ob-title");
  if (!modal || !inp) return;

  if (titleEl) {
    titleEl.textContent = allowCancel ? "SWITCH PROFILE / ROLE" : "WELCOME TO SNIPVR.IQ";
  }
  inp.value = userProfile?.name || "";
  setObRoleSelection(userProfile?.role || "qa");
  if (cancelBtn) cancelBtn.classList.toggle("hidden", !allowCancel);
  modal.dataset.allowCancel = allowCancel ? "1" : "0";
  modal.classList.remove("hidden");
  setTimeout(() => inp.focus(), 20);
}

function activateRoleTab(role) {
  const target = role === "dev" ? "dev" : "qa";
  const btn = document.querySelector(`.tab-btn[data-tab="${target}"]`);
  if (btn) btn.click();
}

function initOnboarding() {
  document.getElementById("ob-role-qa")?.addEventListener("click", () => setObRoleSelection("qa"));
  document.getElementById("ob-role-dev")?.addEventListener("click", () => setObRoleSelection("dev"));

  const saveHandler = async () => {
    const inp = document.getElementById("ob-name-input");
    const name = (inp?.value || "").trim();
    if (!name) {
      await message("Please enter your name to personalize SnipVR.IQ.", {
        title: "Name Required",
        kind: "warning",
      });
      inp?.focus();
      return;
    }
    const prevRole = userProfile?.role;
    saveUserProfile(name, _obSelectedRole);
    document.getElementById("onboarding-modal")?.classList.add("hidden");
    _qaStatusIsIdleGreeting = true;
    updateProfileGreetingUI(true);
    if (!prevRole || prevRole !== userProfile.role) {
      activateRoleTab(userProfile.role);
    }
  };

  document.getElementById("btn-ob-save")?.addEventListener("click", saveHandler);
  document.getElementById("ob-name-input")?.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      saveHandler();
    }
  });
  document.getElementById("btn-ob-cancel")?.addEventListener("click", () => {
    document.getElementById("onboarding-modal")?.classList.add("hidden");
  });
  document.getElementById("ob-backdrop")?.addEventListener("click", () => {
    const modal = document.getElementById("onboarding-modal");
    if (modal?.dataset.allowCancel === "1") {
      modal.classList.add("hidden");
    }
  });
  document.getElementById("btn-user-profile")?.addEventListener("click", () => {
    openOnboardingModal(true);
  });

  userProfile = loadUserProfile();
  if (userProfile) {
    updateProfileGreetingUI(true);
    activateRoleTab(userProfile.role);
  } else {
    openOnboardingModal(false);
  }

  // Keep Morning / Afternoon / Evening greeting live while app stays open
  setInterval(() => updateProfileGreetingUI(false), 60000);
}

// ------------------------------------------------------------
// Reliable GitHub Release Update Checker (Rust-backed + Auto-Prompt)
// ------------------------------------------------------------
function compareSemver(a, b) {
  const pa = String(a).replace(/^v/i, "").split(".").map((n) => parseInt(n, 10) || 0);
  const pb = String(b).replace(/^v/i, "").split(".").map((n) => parseInt(n, 10) || 0);
  for (let i = 0; i < 3; i++) {
    if ((pa[i] || 0) !== (pb[i] || 0)) return (pa[i] || 0) - (pb[i] || 0);
  }
  return 0;
}

async function fetchLatestReleaseJson() {
  try {
    const raw = await invoke("cmd_check_update");
    if (raw && raw.trim().startsWith("{")) {
      return JSON.parse(raw);
    }
  } catch (err) { console.warn("Non-fatal error:", err); }
  const resp = await fetch(GITHUB_RELEASES_API, {
    headers: { Accept: "application/vnd.github+json" },
    cache: "no-store",
  });
  if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
  return await resp.json();
}

async function runUpdateInstallerFlow(latestTag, installer, htmlUrl) {
  if (!installer || !installer.browser_download_url) {
    await invoke("open_url", { url: htmlUrl });
    return;
  }
  const ok = await ask(
    `A new version of SnipVR.IQ (${latestTag}) is ready!\nCurrent version: v${APP_VERSION}\n\nClick "Update Now" to download ${installer.name}, close SnipVR.IQ automatically, and run the installer.`,
    {
      title: `Update Available (${latestTag})`,
      okLabel: "Update Now",
      cancelLabel: "Later",
    }
  );
  if (!ok) {
    localStorage.setItem("snipvr_dismissed_update", latestTag);
    return;
  }
  showProgress(`Downloading ${installer.name} from GitHub Releases...`, 100, true);
  try {
    await invoke("cmd_download_and_install_update", {
      downloadUrl: installer.browser_download_url,
      fileName: installer.name,
    });
  } catch (err) {
    hideProgress();
    await message(`Auto-update failed:\n${err}\n\nOpening GitHub Release page instead.`, {
      title: "Update Error",
      kind: "warning",
    });
    await invoke("open_url", { url: htmlUrl });
  }
}

async function checkForAppUpdates(manual = false) {
  const checkBtn = document.getElementById("btn-check-updates");
  if (manual && checkBtn) checkBtn.disabled = true;
  try {
    const data = await fetchLatestReleaseJson();
    const latestTag = data.tag_name || "";
    const htmlUrl = data.html_url || "https://github.com/xrvnsp/SnipVR.IQ/releases/latest";
    const assets = Array.isArray(data.assets) ? data.assets : [];
    const installer = assets.find((a) => String(a.name || "").toLowerCase().endsWith("-setup.exe"));

    if (latestTag && compareSemver(latestTag, APP_VERSION) > 0) {
      const pill = document.getElementById("btn-update-pill");
      if (pill) {
        pill.textContent = `⬆ Update ${latestTag}`;
        pill.classList.remove("hidden");
        pill.onclick = () => runUpdateInstallerFlow(latestTag, installer, htmlUrl);
      }
      const dismissed = localStorage.getItem("snipvr_dismissed_update");
      if (manual || dismissed !== latestTag) {
        await runUpdateInstallerFlow(latestTag, installer, htmlUrl);
      }
    } else if (manual) {
      await message(`You're already on the latest version of SnipVR.IQ (v${APP_VERSION}).`, {
        title: "Up to Date",
        kind: "success",
      });
    }
  } catch (err) {
    if (manual) {
      await message(`Could not check for updates right now:\n${err}`, {
        title: "Update Check Failed",
        kind: "warning",
      });
    }
  } finally {
    if (manual && checkBtn) checkBtn.disabled = false;
  }
}

document.getElementById("btn-check-updates")?.addEventListener("click", () => {
  checkForAppUpdates(true);
});

const verBadge = document.getElementById("app-version-badge");
if (verBadge) verBadge.textContent = `RUST · v${APP_VERSION}`;

initOnboarding();
init();
setTimeout(() => checkForAppUpdates(false), 2000);
setInterval(() => checkForAppUpdates(false), 30 * 60 * 1000);
