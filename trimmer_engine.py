import json
import os
import re
import shutil
import subprocess
import sys
from dataclasses import dataclass
from typing import Callable, List, Optional, Tuple

import cv2
import numpy as np


@dataclass
class DetectionResult:
    video_path: str
    duration: float
    fps: float
    start_time: float
    end_time: float
    black_fades: List[Tuple[float, float]]
    confidence_start: float
    confidence_end: float
    has_metrics_overlay: bool = False
    metrics_coverage: float = 0.0
    has_audio_issue: bool = False
    audio_status: str = "OK"
    mean_volume_db: Optional[float] = None


def find_ffmpeg(custom_path: Optional[str] = None) -> str:
    """Locate ffmpeg executable on Windows/Linux (PyInstaller bundle, app folder, or PATH)."""
    if custom_path and os.path.isfile(custom_path):
        return custom_path
    search_dirs = []
    if getattr(sys, "frozen", False):
        if hasattr(sys, "_MEIPASS"):
            search_dirs.append(sys._MEIPASS)
        search_dirs.append(os.path.dirname(sys.executable))
    search_dirs.append(os.path.dirname(os.path.abspath(__file__)))
    for d in search_dirs:
        for sub in ("ffmpeg.exe", os.path.join("ffmpeg", "ffmpeg.exe"), "ffmpeg"):
            c = os.path.join(d, sub)
            if os.path.isfile(c):
                return c
    which_ff = shutil.which("ffmpeg")
    if which_ff:
        return which_ff
    try:
        import imageio_ffmpeg
        ff_exe = imageio_ffmpeg.get_ffmpeg_exe()
        if ff_exe and os.path.isfile(ff_exe):
            return ff_exe
    except Exception:
        pass
    return "ffmpeg"


def extract_frame_features(frame: np.ndarray) -> np.ndarray:
    """Extract a compact, illumination- and color-aware feature vector from a BGR frame."""
    small = cv2.resize(frame, (64, 64), interpolation=cv2.INTER_AREA)
    hsv = cv2.cvtColor(small, cv2.COLOR_BGR2HSV)
    gray = cv2.cvtColor(small, cv2.COLOR_BGR2GRAY)

    # 1. HSV histograms (H: 16 bins, S: 8 bins, V: 8 bins) -> 32 dims
    h_hist = cv2.calcHist([hsv], [0], None, [16], [0, 180]).flatten()
    s_hist = cv2.calcHist([hsv], [1], None, [8], [0, 256]).flatten()
    v_hist = cv2.calcHist([hsv], [2], None, [8], [0, 256]).flatten()

    h_hist /= (h_hist.sum() + 1e-6)
    s_hist /= (s_hist.sum() + 1e-6)
    v_hist /= (v_hist.sum() + 1e-6)

    # 2. 4x4 spatial grid mean BGR + HSV stats -> 96 dims
    grid_feats = []
    step = 16
    for y in range(0, 64, step):
        for x in range(0, 64, step):
            patch_bgr = small[y : y + step, x : x + step].astype(np.float32) / 255.0
            patch_hsv = hsv[y : y + step, x : x + step].astype(np.float32) / 255.0
            grid_feats.extend(patch_bgr.mean(axis=(0, 1)).tolist())
            grid_feats.extend(patch_hsv.mean(axis=(0, 1)).tolist())

    # 3. Global stats: mean/std luma, mean/std saturation, edge density -> 5 dims
    edges = cv2.Canny(gray, 50, 150)
    global_stats = [
        float(gray.mean() / 255.0),
        float(gray.std() / 255.0),
        float(hsv[:, :, 1].mean() / 255.0),
        float(hsv[:, :, 1].std() / 255.0),
        float((edges > 0).mean()),
    ]

    vec = np.concatenate(
        [h_hist, s_hist, v_hist, np.array(grid_feats, dtype=np.float32), np.array(global_stats, dtype=np.float32)]
    ).astype(np.float32)
    norm = np.linalg.norm(vec)
    if norm > 1e-6:
        vec /= norm
    return vec


def detect_quest_three_dots(frame: np.ndarray) -> bool:
    """
    Strictly detect Meta Quest's 3 horizontal pulsing white loading dots using
    morphological top-hat + equidistant isolated-triplet geometry + neutral background guard.
    """
    h, w = frame.shape[:2]
    y0, y1 = int(h * 0.48), int(h * 0.82)
    x0, x1 = int(w * 0.32), int(w * 0.72)
    roi = frame[y0:y1, x0:x1]
    gray = cv2.cvtColor(roi, cv2.COLOR_BGR2GRAY)
    hsv = cv2.cvtColor(roi, cv2.COLOR_BGR2HSV)

    ksize = max(11, int(round(w * 0.015)) | 1)
    kernel = cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (ksize, ksize))
    tophat = cv2.morphologyEx(gray, cv2.MORPH_TOPHAT, kernel)

    mask = ((tophat > 38) & (gray > 140) & (hsv[:, :, 1] < 65)).astype(np.uint8) * 255
    n, _, stats, cents = cv2.connectedComponentsWithStats(mask, connectivity=8)

    min_d = max(3, int(w * 0.003))
    max_d = max(14, int(w * 0.018))
    dots = []
    for i in range(1, n):
        bw, bh, area = stats[i, 2], stats[i, 3], stats[i, 4]
        if min_d <= bw <= max_d and min_d <= bh <= max_d:
            aspect = bw / max(1, bh)
            fill = area / max(1, bw * bh)
            if 0.65 <= aspect <= 1.55 and fill >= 0.48:
                dots.append((float(cents[i][0]), float(cents[i][1]), int(bw), int(bh)))

    if len(dots) < 3:
        return False

    dots.sort(key=lambda d: d[0])
    min_dx = w * 0.014
    max_dx = w * 0.042
    max_dy = max(4.0, h * 0.008)

    for i in range(len(dots)):
        for j in range(i + 1, len(dots)):
            dx1 = dots[j][0] - dots[i][0]
            if not (min_dx <= dx1 <= max_dx):
                continue
            if abs(dots[j][1] - dots[i][1]) > max_dy:
                continue
            for k in range(j + 1, len(dots)):
                dx2 = dots[k][0] - dots[j][0]
                if not (min_dx <= dx2 <= max_dx):
                    continue
                if abs(dots[k][1] - dots[j][1]) > max_dy:
                    continue
                if abs(dx1 - dx2) > max(3.5, dx1 * 0.22):
                    continue
                band_y = (dots[i][1] + dots[j][1] + dots[k][1]) / 3.0
                left_bound = dots[i][0] - dx1 * 1.4
                right_bound = dots[k][0] + dx2 * 1.4
                neighbors = 0
                for m, d in enumerate(dots):
                    if m in (i, j, k):
                        continue
                    if abs(d[1] - band_y) <= max(14.0, h * 0.025) and left_bound <= d[0] <= right_bound:
                        neighbors += 1
                if neighbors == 0:
                    # Verify local background around the 3 dots is neutral/low-saturation (passthrough or dark void, not bright VR sky/sand)
                    cx, cy = int(dots[j][0]), int(band_y)
                    pad = max(16, int(dx1 * 1.2))
                    patch_hsv = hsv[max(0, cy - pad):min(hsv.shape[0], cy + pad), max(0, cx - pad):min(hsv.shape[1], cx + pad)]
                    if patch_hsv.size > 0:
                        med_s = float(np.median(patch_hsv[:, :, 1]))
                        med_v = float(np.median(patch_hsv[:, :, 2]))
                        # Quest 3-dots sit on either dark loading void (med_v < 110) or neutral passthrough room (med_s < 70 & med_v < 150)
                        if med_v < 110.0 or (med_s < 70.0 and med_v < 150.0):
                            return True
    return False


def has_ovr_metrics_hud(frame: np.ndarray) -> bool:
    """Detect OVR Metrics Tool neon-green HUD text pinned in the top-center band."""
    h, w = frame.shape[:2]
    roi = frame[0 : max(1, int(h * 0.16)), int(w * 0.30) : int(w * 0.72)]
    b, g, r = cv2.split(roi)
    neon_green = (g > 150) & (g.astype(np.int16) - r.astype(np.int16) > 60) & (g.astype(np.int16) - b.astype(np.int16) > 60)
    return float(neon_green.mean()) > 0.0012


def get_video_info(video_path: str) -> Tuple[float, float, int]:
    """Return (fps, duration_sec, total_frames)."""
    cap = cv2.VideoCapture(video_path)
    if not cap.isOpened():
        raise ValueError(f"Cannot open video: {video_path}")
    fps = cap.get(cv2.CAP_PROP_FPS) or 30.0
    total_frames = int(cap.get(cv2.CAP_PROP_FRAME_COUNT))
    duration = total_frames / fps if fps > 0 else 0.0
    cap.release()
    return float(fps), float(duration), total_frames


class TrainableTrimModel:
    """
    Lightweight trainable model that learns 'unwanted' (app initialization / VR shell / outro)
    vs 'keep' (center app/gameplay) frames using stored feature prototypes +
    top-k nearest-neighbor cosine similarity.
    """

    def __init__(self) -> None:
        self.unwanted_features: Optional[np.ndarray] = None
        self.keep_features: Optional[np.ndarray] = None
        self.training_records: List[dict] = []

    def is_trained(self) -> bool:
        return (
            self.unwanted_features is not None
            and len(self.unwanted_features) > 0
            and self.keep_features is not None
            and len(self.keep_features) > 0
        )

    def add_training_example(
        self,
        video_path: str,
        keep_start_sec: float,
        keep_end_sec: float,
        sample_interval_sec: float = 0.5,
        progress_cb: Optional[Callable[[str], None]] = None,
    ) -> Tuple[int, int]:
        """Single sequential pass to sample frames and add to training set."""
        cap = cv2.VideoCapture(video_path)
        if not cap.isOpened():
            raise ValueError(f"Cannot open video: {video_path}")

        fps = cap.get(cv2.CAP_PROP_FPS) or 30.0
        total_frames = int(cap.get(cv2.CAP_PROP_FRAME_COUNT))
        duration = total_frames / fps if fps > 0 else 0.0

        if keep_start_sec < 0 or keep_end_sec <= keep_start_sec or keep_end_sec > duration + 0.5:
            cap.release()
            raise ValueError("Invalid keep_start_sec / keep_end_sec range.")

        step = max(1, int(round(fps * sample_interval_sec)))
        unwanted_list = []
        keep_list = []
        frame_idx = 0

        while True:
            ret = cap.grab()
            if not ret:
                break
            if frame_idx % step == 0:
                ok, frame = cap.retrieve()
                if ok:
                    t = frame_idx / fps
                    gray_mean = float(cv2.cvtColor(cv2.resize(frame, (32, 32)), cv2.COLOR_BGR2GRAY).mean())
                    if gray_mean > 15.0:
                        feat = extract_frame_features(frame)
                        if keep_start_sec <= t <= keep_end_sec:
                            keep_list.append(feat)
                        else:
                            unwanted_list.append(feat)
                    if progress_cb:
                        progress_cb(f"Training on {os.path.basename(video_path)}: {t:.1f}s / {duration:.1f}s")
            frame_idx += 1

        cap.release()

        if unwanted_list:
            u_arr = np.vstack(unwanted_list)
            self.unwanted_features = u_arr if self.unwanted_features is None else np.vstack([self.unwanted_features, u_arr])
        if keep_list:
            k_arr = np.vstack(keep_list)
            self.keep_features = k_arr if self.keep_features is None else np.vstack([self.keep_features, k_arr])

        self.training_records.append(
            {
                "video": os.path.basename(video_path),
                "keep_start_sec": round(keep_start_sec, 3),
                "keep_end_sec": round(keep_end_sec, 3),
                "unwanted_samples": len(unwanted_list),
                "keep_samples": len(keep_list),
            }
        )
        return len(unwanted_list), len(keep_list)

    def score_frame(self, frame: np.ndarray) -> float:
        """Positive score -> 'keep' (center); negative score -> 'unwanted' (intro/outro)."""
        if not self.is_trained():
            return 0.0
        feat = extract_frame_features(frame)
        sim_keep = np.dot(self.keep_features, feat)
        sim_unwanted = np.dot(self.unwanted_features, feat)

        k_top = min(5, len(sim_keep))
        u_top = min(5, len(sim_unwanted))
        keep_score = float(np.sort(sim_keep)[-k_top:].mean())
        unwanted_score = float(np.sort(sim_unwanted)[-u_top:].mean())
        return keep_score - unwanted_score

    def save(self, model_path: str) -> None:
        if not self.is_trained():
            raise ValueError("Model has not been trained yet.")
        np.savez_compressed(
            model_path,
            unwanted_features=self.unwanted_features,
            keep_features=self.keep_features,
            records_json=np.array([json.dumps(self.training_records)]),
        )

    @classmethod
    def load(cls, model_path: str) -> "TrainableTrimModel":
        data = np.load(model_path, allow_pickle=False)
        model = cls()
        model.unwanted_features = data["unwanted_features"]
        model.keep_features = data["keep_features"]
        if "records_json" in data:
            model.training_records = json.loads(str(data["records_json"][0]))
        return model


def detect_trim_points(
    video_path: str,
    model: Optional[TrainableTrimModel] = None,
    black_luma_threshold: float = 18.0,
    black_min_duration: float = 0.05,
    sample_interval_sec: float = 0.2,
    progress_cb: Optional[Callable[[str], None]] = None,
    frame_progress_cb: Optional[Callable[[int, int], None]] = None,
) -> DetectionResult:
    """
    Single-pass sequential scan to:
    1) Detect black fade intervals.
    2) Classify frames using the trained model (if provided).
    3) Return exact (start_time, end_time) omitting app initialization frames and ending black clips.
    """
    cap = cv2.VideoCapture(video_path)
    if not cap.isOpened():
        raise ValueError(f"Cannot open video: {video_path}")

    fps = cap.get(cv2.CAP_PROP_FPS) or 30.0
    total_frames = int(cap.get(cv2.CAP_PROP_FRAME_COUNT))
    duration = total_frames / fps if fps > 0 else 0.0

    # Sample at ~15 fps for black fade detection, and every ~0.2s for classifier
    black_step = max(1, int(round(fps / 15.0)))
    cls_step = max(1, int(round(fps * sample_interval_sec)))

    black_fades: List[Tuple[float, float]] = []
    in_black = False
    black_start = 0.0

    times: List[float] = []
    scores: List[float] = []
    metrics_samples: List[Tuple[float, bool]] = []
    three_dot_hits: List[float] = []
    use_model = model is not None and model.is_trained()

    frame_idx = 0
    while True:
        ret = cap.grab()
        if not ret:
            break

        need_black = (frame_idx % black_step == 0)
        need_cls = use_model and (frame_idx % cls_step == 0)

        if need_black or need_cls:
            ok, frame = cap.retrieve()
            if ok:
                t = frame_idx / fps
                if need_black:
                    small = cv2.resize(frame, (64, 64), interpolation=cv2.INTER_AREA)
                    mean_luma = float(cv2.cvtColor(small, cv2.COLOR_BGR2GRAY).mean())
                    if mean_luma <= black_luma_threshold:
                        if not in_black:
                            in_black = True
                            black_start = t
                    else:
                        if in_black:
                            in_black = False
                            if (t - black_start) >= black_min_duration:
                                black_fades.append((black_start, t))

                if need_cls:
                    times.append(t)
                    scores.append(model.score_frame(frame))
                    if t <= min(35.0, duration * 0.45) and detect_quest_three_dots(frame):
                        three_dot_hits.append(t)
                    if len(times) % 5 == 0:
                        metrics_samples.append((t, has_ovr_metrics_hud(frame)))
                    if progress_cb and len(times) % 15 == 0:
                        progress_cb(f"Analyzing {os.path.basename(video_path)}: {t:.1f}s / {duration:.1f}s")
        if frame_progress_cb and (frame_idx % 15 == 0):
            frame_progress_cb(frame_idx, total_frames)
        frame_idx += 1
    if frame_progress_cb:
        frame_progress_cb(total_frames, total_frames)

    if in_black:
        t_end = frame_idx / fps
        if (t_end - black_start) >= black_min_duration:
            black_fades.append((black_start, t_end))

    cap.release()

    start_time = 0.0
    end_time = duration
    conf_start = 0.5
    conf_end = 0.5

    if scores:
        scores_arr = np.array(scores, dtype=np.float32)
        kernel = np.ones(5, dtype=np.float32) / 5.0
        smooth = np.convolve(scores_arr, kernel, mode="same")
        keep_mask = smooth > 0.0

        # First sustained 'keep' region
        run = 0
        for i, is_keep in enumerate(keep_mask):
            if is_keep:
                run += 1
                if run >= 3:
                    start_idx = max(0, i - 2)
                    while start_idx > 0 and scores_arr[start_idx - 1] > 0:
                        start_idx -= 1
                    start_time = times[start_idx]
                    conf_start = float(min(1.0, abs(smooth[i]) * 5.0))
                    break
            else:
                run = 0

        # Last sustained 'keep' region
        run = 0
        for i in range(len(keep_mask) - 1, -1, -1):
            if keep_mask[i]:
                run += 1
                if run >= 3:
                    end_idx = min(len(times) - 1, i + 2)
                    while end_idx < len(times) - 1 and scores_arr[end_idx + 1] > 0:
                        end_idx += 1
                    end_time = times[end_idx]
                    conf_end = float(min(1.0, abs(smooth[i]) * 5.0))
                    break
            else:
                run = 0

    # STRICT 3-dot loading start point for all videos
    clusters: List[List[float]] = []
    for t_hit in three_dot_hits:
        if not clusters or (t_hit - clusters[-1][-1]) > 1.2:
            clusters.append([t_hit])
        else:
            clusters[-1].append(t_hit)
    valid_clusters = [c for c in clusters if len(c) >= 3]
    if valid_clusters:
        first_cluster = valid_clusters[0]
        start_time = first_cluster[0]
        conf_start = 0.98
    else:
        start_time = 0.0
        conf_start = 0.90

    # Snap ending cut right before the ending black fade (omitting black clip + outro)
    if black_fades:
        if scores:
            candidates = [bf for bf in black_fades if bf[0] > start_time + 1.0 and abs(bf[0] - end_time) <= 5.0]
            if candidates:
                end_time = candidates[0][0]
                conf_end = max(conf_end, 0.95)
        else:
            candidates = [bf for bf in black_fades if bf[0] >= duration * 0.5]
            if candidates:
                end_time = candidates[-1][0]
                conf_end = 0.85

    # Exact start_time from strict 3-dot loading detector
    start_time = max(0.0, min(start_time, duration))
    end_time = max(start_time + 0.1, min(end_time, duration))

    kept_metrics = [flag for t_m, flag in metrics_samples if start_time <= t_m <= end_time]
    if not kept_metrics:
        kept_metrics = [flag for _, flag in metrics_samples]
    metrics_cov = float(sum(kept_metrics) / len(kept_metrics)) if kept_metrics else 0.0
    has_metrics = metrics_cov >= 0.40

    has_audio_issue, audio_status, mean_vol = check_audio_status(video_path, start_time, end_time)

    return DetectionResult(
        video_path=video_path,
        duration=duration,
        fps=fps,
        start_time=round(start_time, 3),
        end_time=round(end_time, 3),
        black_fades=black_fades,
        confidence_start=round(conf_start, 2),
        confidence_end=round(conf_end, 2),
        has_metrics_overlay=has_metrics,
        metrics_coverage=round(metrics_cov, 2),
        has_audio_issue=has_audio_issue,
        audio_status=audio_status,
        mean_volume_db=mean_vol,
    )


def trim_video_ffmpeg(
    input_path: str,
    output_path: str,
    start_sec: float,
    end_sec: float,
    reencode: bool = True,
    ffmpeg_bin: Optional[str] = None,
    progress_cb: Optional[Callable[[float], None]] = None,
) -> None:
    """Trim video to [start_sec, end_sec] using ffmpeg with live percentage progress."""
    exe = find_ffmpeg(ffmpeg_bin)
    os.makedirs(os.path.dirname(os.path.abspath(output_path)), exist_ok=True)
    duration = max(0.1, end_sec - start_sec)

    base_cmd = [
        exe,
        "-y",
        "-ss", f"{start_sec:.3f}",
        "-i", input_path,
        "-t", f"{duration:.3f}",
    ]
    if reencode:
        base_cmd += [
            "-c:v", "libx264",
            "-preset", "fast",
            "-crf", "18",
            "-c:a", "aac",
            "-b:a", "192k",
        ]
    else:
        base_cmd += ["-c", "copy"]

    cmd = base_cmd + ["-progress", "pipe:1", "-nostats", "-loglevel", "warning", output_path]
    kwargs = {
        "stdin": subprocess.DEVNULL,
        "stdout": subprocess.PIPE,
        "stderr": subprocess.STDOUT,
        "text": True,
        "encoding": "utf-8",
        "errors": "replace",
        "bufsize": 1,
    }
    if os.name == "nt":
        kwargs["creationflags"] = getattr(subprocess, "CREATE_NO_WINDOW", 0x08000000)

    proc = subprocess.Popen(cmd, **kwargs)
    tail_logs: List[str] = []
    if proc.stdout:
        for raw_line in proc.stdout:
            line = raw_line.strip()
            if not line:
                continue
            if line.startswith("out_time_us="):
                try:
                    val = int(line.split("=", 1)[1])
                    pct = min(100.0, max(0.0, (val / 1_000_000.0) / duration * 100.0))
                    if progress_cb:
                        progress_cb(pct)
                except ValueError:
                    pass
            elif line.startswith("out_time="):
                try:
                    parts = line.split("=", 1)[1].split(":")
                    if len(parts) == 3:
                        sec_val = int(parts[0]) * 3600 + int(parts[1]) * 60 + float(parts[2])
                        pct = min(100.0, max(0.0, (sec_val / duration) * 100.0))
                        if progress_cb:
                            progress_cb(pct)
                except ValueError:
                    pass
            elif line == "progress=end" and progress_cb:
                progress_cb(100.0)
            elif "=" not in line:
                tail_logs.append(line)
                if len(tail_logs) > 25:
                    tail_logs.pop(0)

    ret = proc.wait()
    if ret != 0:
        raise RuntimeError("FFmpeg failed:\n" + "\n".join(tail_logs[-15:]))


def check_audio_status(
    video_path: str,
    start_sec: float = 0.0,
    end_sec: Optional[float] = None,
    ffmpeg_bin: Optional[str] = None,
) -> Tuple[bool, str, Optional[float]]:
    """
    Check if audio is missing or silent/muted during the kept clip via FFmpeg volumedetect.
    Returns (has_audio_issue, status_label, mean_volume_db).
    """
    exe = find_ffmpeg(ffmpeg_bin)
    # Scan the ENTIRE kept clip (audio-only -vn volumedetect is super fast) so quiet login/activation intros never cause false MUTED warnings
    cmd = [exe, "-ss", f"{max(0.0, start_sec):.3f}"]
    if end_sec is not None and end_sec > start_sec:
        cmd += ["-t", f"{max(1.0, end_sec - start_sec):.3f}"]
    cmd += [
        "-i", video_path,
        "-af", "volumedetect",
        "-vn",
        "-f", "null",
        "-",
    ]
    kwargs = {
        "stdin": subprocess.DEVNULL,
        "stdout": subprocess.PIPE,
        "stderr": subprocess.STDOUT,
        "text": True,
        "encoding": "utf-8",
        "errors": "replace",
    }
    if os.name == "nt":
        kwargs["creationflags"] = getattr(subprocess, "CREATE_NO_WINDOW", 0x08000000)

    try:
        res = subprocess.run(cmd, **kwargs, timeout=25)
        out = res.stdout or ""
    except Exception:
        return False, "OK", None

    m_mean = re.search(r"mean_volume:\s*([-\d\.]+)\s*dB", out)
    m_max = re.search(r"max_volume:\s*([-\d\.]+)\s*dB", out)

    if "does not contain any stream" in out or (not m_mean and not m_max):
        return True, "⚠ NO AUDIO", None

    mean_db = float(m_mean.group(1)) if m_mean else -91.0
    max_db = float(m_max.group(1)) if m_max else -91.0

    if max_db <= -35.0 or (mean_db <= -48.0 and max_db <= -25.0):
        return True, "⚠ MUTED", round(mean_db, 1)
    return False, "OK", round(mean_db, 1)


def _adb_cache_dir() -> str:
    base_dir = os.environ.get("LOCALAPPDATA") or os.path.expanduser("~")
    return os.path.join(base_dir, "SnipVR.IQ", "platform_tools")


def find_adb() -> Optional[str]:
    """Locate bundled or cached adb.exe (PyInstaller _MEIPASS, app folder, LocalAppData cache, or PATH)."""
    search_paths = []
    if getattr(sys, "frozen", False):
        if hasattr(sys, "_MEIPASS"):
            search_paths.append(os.path.join(sys._MEIPASS, "adb.exe"))
        exe_dir = os.path.dirname(sys.executable)
        search_paths.append(os.path.join(exe_dir, "adb.exe"))
        search_paths.append(os.path.join(exe_dir, "platform_tools", "adb.exe"))
    app_dir = os.path.dirname(os.path.abspath(__file__))
    search_paths.extend([
        os.path.join(app_dir, "adb.exe"),
        os.path.join(app_dir, "platform_tools", "adb.exe"),
        os.path.join(_adb_cache_dir(), "adb.exe"),
        os.path.join(os.path.expanduser("~"), "AppData", "Local", "Android", "Sdk", "platform-tools", "adb.exe"),
        r"C:\Program Files\Meta VR Developer Hub\resources\bin\adb.exe",
        r"C:\Program Files\Meta Quest Developer Hub\resources\bin\adb.exe",
        r"C:\platform-tools\adb.exe",
    ])
    for p in search_paths:
        if os.path.isfile(p):
            return p
    which_adb = shutil.which("adb")
    if which_adb:
        return which_adb
    return None


def ensure_adb(progress_cb: Optional[Callable[[str], None]] = None) -> str:
    """Return path to adb.exe, automatically downloading Google Platform-Tools on Windows if missing."""
    existing = find_adb()
    if existing:
        return existing
    if os.name != "nt":
        raise RuntimeError("ADB not found in PATH.")

    import io
    import urllib.request
    import zipfile

    cache_dir = _adb_cache_dir()
    os.makedirs(cache_dir, exist_ok=True)
    url = "https://dl.google.com/android/repository/platform-tools-latest-windows.zip"
    if progress_cb:
        progress_cb("Downloading Google ADB Platform-Tools (one-time setup)...")
    try:
        with urllib.request.urlopen(url, timeout=60) as resp:
            data = resp.read()
        with zipfile.ZipFile(io.BytesIO(data)) as zf:
            for member in zf.namelist():
                base_name = os.path.basename(member)
                if base_name in ("adb.exe", "AdbWinApi.dll", "AdbWinUsbApi.dll"):
                    target = os.path.join(cache_dir, base_name)
                    with zf.open(member) as src, open(target, "wb") as dst:
                        dst.write(src.read())
    except Exception as exc:
        raise RuntimeError(
            f"Could not auto-download ADB ({exc}).\n\n"
            "Check your internet connection or place adb.exe + AdbWinApi.dll + AdbWinUsbApi.dll next to SnipVR.IQ.exe."
        )

    adb_exe = os.path.join(cache_dir, "adb.exe")
    if not os.path.isfile(adb_exe):
        raise RuntimeError("ADB download completed but adb.exe was not found in archive.")
    return adb_exe


def _adb_run_kwargs() -> dict:
    kwargs = {
        "stdin": subprocess.DEVNULL,
        "stdout": subprocess.PIPE,
        "stderr": subprocess.PIPE,
        "text": True,
        "encoding": "utf-8",
        "errors": "replace",
    }
    if os.name == "nt":
        kwargs["creationflags"] = getattr(subprocess, "CREATE_NO_WINDOW", 0x08000000)
    return kwargs


def get_quest_status(auto_download_adb: bool = False, progress_cb: Optional[Callable[[str], None]] = None) -> dict:
    """
    Check if a Meta Quest is connected over USB and return the latest video in /sdcard/Oculus/VideoShots.
    Returns dict: {adb_ready, connected, device_id, latest_video, total_videos, error}.
    """
    adb = ensure_adb(progress_cb=progress_cb) if auto_download_adb else find_adb()
    if not adb:
        return {"adb_ready": False, "connected": False, "device_id": None, "latest_video": None, "total_videos": 0, "error": None}

    kwargs = _adb_run_kwargs()
    try:
        dev_res = subprocess.run([adb, "devices"], **kwargs, timeout=10)
        lines = [l.strip() for l in (dev_res.stdout or "").splitlines()[1:] if l.strip()]
        connected = [l.split()[0] for l in lines if l.endswith("\tdevice") or " device" in l]
        if not connected:
            return {"adb_ready": True, "connected": False, "device_id": None, "latest_video": None, "total_videos": 0, "error": None}

        remote_dir = "/sdcard/Oculus/VideoShots"
        ls_res = subprocess.run([adb, "shell", f"ls -1t {remote_dir}"], **kwargs, timeout=10)
        mp4s = [f.strip() for f in (ls_res.stdout or "").splitlines() if f.strip().lower().endswith(".mp4")]
        return {
            "adb_ready": True,
            "connected": True,
            "device_id": connected[0],
            "latest_video": mp4s[0] if mp4s else None,
            "total_videos": len(mp4s),
            "error": None,
        }
    except Exception as exc:
        return {"adb_ready": True, "connected": False, "device_id": None, "latest_video": None, "total_videos": 0, "error": str(exc)}


def pull_from_quest_adb(
    dest_dir: str,
    latest_only: bool = False,
    progress_cb: Optional[Callable[[str], None]] = None,
) -> List[str]:
    """Pull latest or all new .mp4 recordings from a USB-connected Meta Quest (/sdcard/Oculus/VideoShots/)."""
    adb = ensure_adb(progress_cb=progress_cb)
    kwargs = _adb_run_kwargs()

    dev_res = subprocess.run([adb, "devices"], **kwargs, timeout=15)
    lines = [l.strip() for l in (dev_res.stdout or "").splitlines()[1:] if l.strip()]
    connected = [l for l in lines if l.endswith("\tdevice") or " device" in l]
    if not connected:
        raise RuntimeError(
            "No authorized Meta Quest detected over USB.\n\n"
            "1. Connect your Quest via USB cable.\n"
            "2. Enable Developer Mode / USB Debugging and tap 'Allow' inside the headset."
        )

    remote_dir = "/sdcard/Oculus/VideoShots"
    ls_res = subprocess.run([adb, "shell", f"ls -1t {remote_dir}"], **kwargs, timeout=15)
    remote_files = [
        f.strip()
        for f in (ls_res.stdout or "").splitlines()
        if f.strip().lower().endswith(".mp4")
    ]
    if not remote_files:
        return []

    targets = [remote_files[0]] if latest_only else remote_files
    os.makedirs(dest_dir, exist_ok=True)
    pulled: List[str] = []
    for idx, fname in enumerate(targets, start=1):
        local_path = os.path.join(dest_dir, fname)
        if not latest_only and os.path.isfile(local_path) and os.path.getsize(local_path) > 0:
            continue
        if progress_cb:
            progress_cb(f"Pulling from Quest ({idx}/{len(targets)}): {fname}...")
        pull_res = subprocess.run([adb, "pull", f"{remote_dir}/{fname}", local_path], **kwargs, timeout=180)
        if pull_res.returncode == 0 and os.path.isfile(local_path):
            pulled.append(local_path)
    return pulled


def list_quest_videos_adb(progress_cb: Optional[Callable[[str], None]] = None) -> List[Tuple[str, str]]:
    """List .mp4 files in /sdcard/Oculus/VideoShots (newest first) WITHOUT copying them locally."""
    adb = ensure_adb(progress_cb=progress_cb)
    kwargs = _adb_run_kwargs()

    dev_res = subprocess.run([adb, "devices"], **kwargs, timeout=15)
    lines = [l.strip() for l in (dev_res.stdout or "").splitlines()[1:] if l.strip()]
    connected = [l for l in lines if l.endswith("\tdevice") or " device" in l]
    if not connected:
        raise RuntimeError(
            "No authorized Meta Quest detected over USB.\n\n"
            "1. Connect your Quest via USB cable.\n"
            "2. Enable Developer Mode / USB Debugging and tap 'Allow' inside the headset."
        )

    remote_dir = "/sdcard/Oculus/VideoShots"
    ls_res = subprocess.run([adb, "shell", f"ls -lh -t {remote_dir}"], **kwargs, timeout=15)
    items: List[Tuple[str, str]] = []
    for line in (ls_res.stdout or "").splitlines():
        parts = line.split()
        if not parts:
            continue
        fname = parts[-1].strip()
        if not fname.lower().endswith(".mp4"):
            continue
        size_str = parts[4] if len(parts) >= 5 else ""
        items.append((fname, size_str))
    return items


def pull_quest_files_adb(
    filenames: List[str],
    dest_dir: str,
    progress_cb: Optional[Callable[[str], None]] = None,
) -> List[str]:
    """Pull ONLY the specified filenames from /sdcard/Oculus/VideoShots into dest_dir (temp folder)."""
    if not filenames:
        return []
    adb = ensure_adb(progress_cb=progress_cb)
    kwargs = _adb_run_kwargs()
    remote_dir = "/sdcard/Oculus/VideoShots"
    os.makedirs(dest_dir, exist_ok=True)
    pulled: List[str] = []
    for idx, fname in enumerate(filenames, start=1):
        local_path = os.path.join(dest_dir, fname)
        if progress_cb:
            progress_cb(f"Loading from Quest ({idx}/{len(filenames)}): {fname}...")
        pull_res = subprocess.run([adb, "pull", f"{remote_dir}/{fname}", local_path], **kwargs, timeout=180)
        if pull_res.returncode == 0 and os.path.isfile(local_path):
            pulled.append(local_path)
    return pulled


def pull_latest_screenshot_adb(
    dest_dir: str,
    progress_cb: Optional[Callable[[str], None]] = None,
) -> Optional[str]:
    """Pull the newest screenshot (.jpg/.png) from /sdcard/Oculus/Screenshots into dest_dir."""
    adb = ensure_adb(progress_cb=progress_cb)
    kwargs = _adb_run_kwargs()

    dev_res = subprocess.run([adb, "devices"], **kwargs, timeout=15)
    lines = [l.strip() for l in (dev_res.stdout or "").splitlines()[1:] if l.strip()]
    connected = [l for l in lines if l.endswith("\tdevice") or " device" in l]
    if not connected:
        raise RuntimeError(
            "No authorized Meta Quest detected over USB.\n\n"
            "1. Connect your Quest via USB cable.\n"
            "2. Enable Developer Mode / USB Debugging and tap 'Allow' inside the headset."
        )

    remote_dir = "/sdcard/Oculus/Screenshots"
    ls_res = subprocess.run([adb, "shell", f"ls -1t {remote_dir}"], **kwargs, timeout=15)
    shots = [
        f.strip()
        for f in (ls_res.stdout or "").splitlines()
        if f.strip().lower().endswith((".jpg", ".jpeg", ".png"))
    ]
    if not shots:
        return None

    latest = shots[0]
    os.makedirs(dest_dir, exist_ok=True)
    local_path = os.path.join(dest_dir, latest)
    if progress_cb:
        progress_cb(f"Pulling latest Quest screenshot: {latest}...")
    pull_res = subprocess.run([adb, "pull", f"{remote_dir}/{latest}", local_path], **kwargs, timeout=60)
    if pull_res.returncode == 0 and os.path.isfile(local_path):
        return local_path
    return None


def _ensure_quest_connected(adb: str) -> None:
    kwargs = _adb_run_kwargs()
    dev_res = subprocess.run([adb, "devices"], **kwargs, timeout=15)
    lines = [l.strip() for l in (dev_res.stdout or "").splitlines()[1:] if l.strip()]
    connected = [l for l in lines if l.endswith("\tdevice") or " device" in l]
    if not connected:
        raise RuntimeError(
            "No authorized Meta Quest detected over USB.\n\n"
            "1. Connect your Quest via USB cable.\n"
            "2. Enable Developer Mode / USB Debugging and tap 'Allow' inside the headset."
        )


def pull_todays_quest_media_adb(
    remote_dir: str,
    extensions: Tuple[str, ...],
    dest_dir: str,
    progress_cb: Optional[Callable[[str], None]] = None,
) -> List[str]:
    """
    Pull all files in remote_dir matching today's date (either in filename YYYYMMDD or mtime YYYY-MM-DD).
    """
    import datetime

    adb = ensure_adb(progress_cb=progress_cb)
    _ensure_quest_connected(adb)
    kwargs = _adb_run_kwargs()

    today_iso = datetime.date.today().strftime("%Y-%m-%d")
    today_compact = datetime.date.today().strftime("%Y%m%d")

    # Query Quest for file listing with ISO dates (stat / ls -l)
    cmd_ls = f"for f in {remote_dir}/*; do [ -f \"$f\" ] && stat -c '%y|%n' \"$f\"; done"
    ls_res = subprocess.run([adb, "shell", cmd_ls], **kwargs, timeout=20)
    raw_lines = [l.strip() for l in (ls_res.stdout or "").splitlines() if "|" in l]

    matched_files: List[str] = []
    if raw_lines:
        for line in raw_lines:
            date_part, full_path = line.split("|", 1)
            fname = os.path.basename(full_path.strip())
            if not fname.lower().endswith(extensions):
                continue
            if date_part.startswith(today_iso) or (today_compact in fname):
                matched_files.append(fname)
    else:
        # Fallback to plain ls -1t + filename date match
        fb = subprocess.run([adb, "shell", f"ls -1t {remote_dir}"], **kwargs, timeout=15)
        for line in (fb.stdout or "").splitlines():
            fname = line.strip()
            if fname.lower().endswith(extensions) and (today_compact in fname):
                matched_files.append(fname)

    if not matched_files:
        return []

    os.makedirs(dest_dir, exist_ok=True)
    pulled: List[str] = []
    for idx, fname in enumerate(matched_files, start=1):
        local_path = os.path.join(dest_dir, fname)
        if progress_cb:
            progress_cb(f"Pulling ({idx}/{len(matched_files)}): {fname}...")
        res = subprocess.run([adb, "pull", f"{remote_dir}/{fname}", local_path], **kwargs, timeout=180)
        if res.returncode == 0 and os.path.isfile(local_path):
            pulled.append(local_path)
    return pulled


def pull_last_app_logs_adb(
    dest_dir: str,
    filter_keyword: str = "",
    progress_cb: Optional[Callable[[str], None]] = None,
) -> Tuple[str, str, int, str]:
    """
    Pull full Unity / AndroidRuntime / DEBUG logs + last-run app PID logs from Meta Quest,
    plus any persistent .log file under /sdcard/Android/data/<package>/files/.
    Also expands Quest's logcat ring buffer to 16M so future runs aren't quickly overwritten.
    Returns (saved_path, preview_text, total_lines, detected_app_label).
    """
    import datetime

    adb = ensure_adb(progress_cb=progress_cb)
    _ensure_quest_connected(adb)
    kwargs = _adb_run_kwargs()

    if progress_cb:
        progress_cb("Pulling Unity, AndroidRuntime, DEBUG & full app logs from Quest...")

    # 1. Dump clean Unity + AndroidRuntime + DEBUG (native crashes) buffer directly
    unity_res = subprocess.run(
        [adb, "logcat", "-d", "-v", "threadtime", "-s", "Unity", "AndroidRuntime", "DEBUG"],
        **kwargs,
        timeout=30,
    )
    unity_lines = [l for l in (unity_res.stdout or "").splitlines() if not l.startswith("--------- beginning of")]

    # 2. Dump main + system + crash buffers to detect last launched app package & PID
    res = subprocess.run(
        [adb, "logcat", "-d", "-b", "main", "-b", "system", "-b", "crash", "-v", "threadtime"],
        **kwargs,
        timeout=45,
    )
    all_lines = (res.stdout or "").splitlines()

    # Best-effort: bump Quest logcat ring buffer to 16M so Horizon OS doesn't overwrite Unity logs every few minutes
    try:
        subprocess.run([adb, "logcat", "-G", "16M"], **kwargs, timeout=5)
    except Exception:
        pass

    skip_prefixes = (
        "com.oculus.",
        "com.meta.",
        "com.android.",
        "android.",
        "com.google.",
        "com.qualcomm.",
        "com.facebook.",
    )
    detected_pkg: Optional[str] = None
    detected_pid: Optional[str] = None

    pat_start = re.compile(r"Start proc\s+(\d+):([A-Za-z0-9_\.]+)/")
    pat_focus = re.compile(r"pid:\s*(\d+).*?rootActivityPkg:\s*([A-Za-z0-9_\.]+)")

    for ln in reversed(all_lines):
        m = pat_start.search(ln)
        if m:
            pid_c, pkg_c = m.group(1), m.group(2)
            if not pkg_c.startswith(skip_prefixes):
                detected_pid, detected_pkg = pid_c, pkg_c
                break
        m2 = pat_focus.search(ln)
        if m2:
            pid_c, pkg_c = m2.group(1), m2.group(2)
            if not pkg_c.startswith(skip_prefixes):
                detected_pid, detected_pkg = pid_c, pkg_c
                break

    live_pids: List[str] = []
    if detected_pkg:
        try:
            pid_res = subprocess.run([adb, "shell", "pidof", detected_pkg], **kwargs, timeout=8)
            live_pids = [p.strip() for p in (pid_res.stdout or "").split() if p.strip().isdigit()]
        except Exception:
            live_pids = []

    target_pids = set(live_pids)
    if detected_pid:
        target_pids.add(detected_pid)

    kw = filter_keyword.strip()
    if kw:
        tokens = [t.strip().lower() for t in kw.split("|") if t.strip()]
        selected = [ln for ln in all_lines if any(tok in ln.lower() for tok in tokens)]
        label = f"Filter: {kw}"
    else:
        seen = set()
        selected = []
        pkg_lower = (detected_pkg or "").lower()
        for ln in unity_lines:
            if ln not in seen:
                seen.add(ln)
                selected.append(ln)
        for ln in all_lines:
            if "MessageExecutionMonitor" in ln:
                continue
            parts = ln.split()
            line_pid = parts[2] if len(parts) >= 5 else ""
            match = (
                (line_pid in target_pids)
                or (pkg_lower and pkg_lower in ln.lower())
                or any(c in ln for c in ("FATAL EXCEPTION", "Fatal signal", "ANR in "))
            )
            if match and ln not in seen:
                seen.add(ln)
                selected.append(ln)
        pid_str = ", ".join(sorted(target_pids)) if target_pids else "unknown"
        label = f"{detected_pkg or 'Unity/App'} (PID {pid_str})"

    os.makedirs(dest_dir, exist_ok=True)
    stamp = datetime.datetime.now().strftime("%Y%m%d_%H%M%S")
    safe_pkg = re.sub(r"[^A-Za-z0-9_.-]+", "_", detected_pkg or "quest_app")
    app_log_path = os.path.join(dest_dir, f"{safe_pkg}_log_{stamp}.txt")
    with open(app_log_path, "w", encoding="utf-8", errors="replace") as f:
        f.write(
            f"# App: {label}\n"
            f"# Unity/AndroidRuntime/DEBUG lines: {len(unity_lines)}\n"
            f"# Total extracted lines: {len(selected)} (from {len(all_lines)} buffer lines)\n\n"
        )
        f.write("\n".join(selected if selected else all_lines))

    # Save full device logcat backup alongside
    raw_log_path = os.path.join(dest_dir, f"full_device_logcat_{stamp}.txt")
    with open(raw_log_path, "w", encoding="utf-8", errors="replace") as f:
        f.write("\n".join(all_lines))

    # 3. Also check persistent app log files under /sdcard/Android/data/<pkg>/files/ (e.g. STCLogs)
    pulled_persistent: Optional[str] = None
    if detected_pkg:
        try:
            find_cmd = f"find /sdcard/Android/data/{detected_pkg}/files -type f \( -name '*.log' -o -name '*.txt' \) 2>/dev/null"
            f_res = subprocess.run([adb, "shell", find_cmd], **kwargs, timeout=10)
            remote_logs = [l.strip() for l in (f_res.stdout or "").splitlines() if l.strip()]
            if remote_logs:
                # Pick newest via ls -1t
                ls_cmd = "ls -1t " + " ".join(f'"{r}"' for r in remote_logs[:30])
                ls_res = subprocess.run([adb, "shell", ls_cmd], **kwargs, timeout=10)
                ordered = [l.strip() for l in (ls_res.stdout or "").splitlines() if l.strip()]
                newest_remote = ordered[0] if ordered else remote_logs[-1]
                local_pers = os.path.join(dest_dir, f"persistent_{os.path.basename(newest_remote)}")
                p_res = subprocess.run([adb, "pull", newest_remote, local_pers], **kwargs, timeout=30)
                if p_res.returncode == 0 and os.path.isfile(local_pers):
                    pulled_persistent = local_pers
        except Exception:
            pass

    display_lines = (selected if selected else all_lines)[-250:]
    preview = "\n".join(display_lines)
    if pulled_persistent:
        label = f"{label} + persistent log ({os.path.basename(pulled_persistent)})"
    return app_log_path, preview, len(selected), label


def _parse_logcat_ts_seconds(line: str) -> Optional[Tuple[str, float]]:
    """Parse 'MM-DD HH:MM:SS.mmm' from a threadtime logcat line -> ('MM-DD HH:MM:SS', seconds_of_day)."""
    m = re.match(r"^(\d{2}-\d{2}\s+(\d{2}):(\d{2}):(\d{2}))\.(\d{3})", line)
    if not m:
        return None
    ts_str = m.group(1)
    sec = int(m.group(2)) * 3600 + int(m.group(3)) * 60 + int(m.group(4)) + int(m.group(5)) / 1000.0
    return ts_str, sec


def _fmt_dur_hms(sec: float) -> str:
    s = max(0, int(round(sec)))
    h, rem = divmod(s, 3600)
    m, s = divmod(rem, 60)
    if h > 0:
        return f"{h}h {m:02d}m {s:02d}s"
    if m > 0:
        return f"{m}m {s:02d}s"
    return f"{s}s"


def parse_app_sessions_from_logcat(
    all_lines: List[str],
    include_system: bool = False,
) -> List[dict]:
    """
    Segment Quest logcat lines into distinct per-app run sessions (e.g., App A 10:00-11:00,
    App B 11:00-12:00, App A 14:00-15:00). Each session includes both the app's own PID/Unity
    logs AND Horizon OS system events occurring during that exact time window.
    """
    skip_prefixes = (
        "com.oculus.",
        "com.meta.",
        "com.android.",
        "android.",
        "com.google.",
        "com.qualcomm.",
        "com.facebook.",
        "com.horizon.",
    )

    pat_start = re.compile(r"Start proc\s+(\d+):([A-Za-z0-9_\.]+)/")
    pat_focus = re.compile(r"pid:\s*(\d+).*?rootActivityPkg:\s*([A-Za-z0-9_\.]+)")
    pat_kill = re.compile(r"(?:Killing|Got obituary of|Force stopping)\s+(?:(\d+):)?([A-Za-z0-9_\.]+)")
    pat_gone = re.compile(r"onActivitiesGone:.*?for\s+([A-Za-z0-9_\.]+)")

    # Build raw session spans: list of {package, pid, start_idx, end_idx, start_ts, end_ts, start_sec, end_sec}
    sessions: List[dict] = []
    active: Optional[dict] = None

    def is_allowed(pkg: str) -> bool:
        if include_system:
            return True
        return not pkg.startswith(skip_prefixes)

    for idx, ln in enumerate(all_lines):
        parsed_ts = _parse_logcat_ts_seconds(ln)
        ts_str = parsed_ts[0] if parsed_ts else ""
        ts_sec = parsed_ts[1] if parsed_ts else -1.0

        # 1. Check process start
        m_start = pat_start.search(ln)
        if m_start:
            pid_c, pkg_c = m_start.group(1), m_start.group(2)
            if is_allowed(pkg_c):
                if active is not None:
                    active["end_idx"] = max(active["end_idx"], idx - 1)
                    if not active["end_ts"] and ts_str:
                        active["end_ts"], active["end_sec"] = ts_str, ts_sec
                    sessions.append(active)
                active = {
                    "package": pkg_c,
                    "pid": pid_c,
                    "start_idx": idx,
                    "end_idx": idx,
                    "start_ts": ts_str,
                    "end_ts": ts_str,
                    "start_sec": ts_sec,
                    "end_sec": ts_sec,
                }
                continue

        # 2. Check focused window change (also splits repeated sessions if >180s gap or different app/pid)
        m_foc = pat_focus.search(ln)
        if m_foc:
            pid_c, pkg_c = m_foc.group(1), m_foc.group(2)
            if is_allowed(pkg_c):
                need_new = (
                    active is None
                    or active["package"] != pkg_c
                    or (active["pid"] != pid_c)
                    or (ts_sec >= 0 and active["end_sec"] >= 0 and (ts_sec - active["end_sec"]) > 180.0)
                )
                if need_new:
                    if active is not None:
                        sessions.append(active)
                    active = {
                        "package": pkg_c,
                        "pid": pid_c,
                        "start_idx": idx,
                        "end_idx": idx,
                        "start_ts": ts_str,
                        "end_ts": ts_str,
                        "start_sec": ts_sec,
                        "end_sec": ts_sec,
                    }
                else:
                    active["end_idx"] = idx
                    if ts_str:
                        active["end_ts"], active["end_sec"] = ts_str, ts_sec
                continue

        # 3. Extend active session when matching PID or package appears
        if active is not None:
            parts = ln.split()
            line_pid = parts[2] if len(parts) >= 5 else ""
            if line_pid == active["pid"] or active["package"] in ln:
                # If same PID resumes from sleep/background after >5 min idle gap, start a new session span
                is_resume = ("setVisibility=true" in ln) or ("resumeTopActivity" in ln) or ("onImmersiveActivityAppeared" in ln)
                if is_resume and ts_sec >= 0 and active["end_sec"] >= 0 and (ts_sec - active["end_sec"]) > 300.0:
                    sessions.append(active)
                    active = {
                        "package": active["package"],
                        "pid": active["pid"],
                        "start_idx": idx,
                        "end_idx": idx,
                        "start_ts": ts_str,
                        "end_ts": ts_str,
                        "start_sec": ts_sec,
                        "end_sec": ts_sec,
                    }
                else:
                    active["end_idx"] = idx
                    if ts_str:
                        active["end_ts"], active["end_sec"] = ts_str, ts_sec

            # 4. Check explicit app kill / exit
            m_kill = pat_kill.search(ln)
            m_gone = pat_gone.search(ln)
            if (m_kill and m_kill.group(2) == active["package"]) or (m_gone and m_gone.group(1) == active["package"]):
                active["end_idx"] = idx
                if ts_str:
                    active["end_ts"], active["end_sec"] = ts_str, ts_sec
                sessions.append(active)
                active = None

    if active is not None:
        sessions.append(active)

    # Populate each session with BOTH app/Unity/PID lines AND Horizon OS system events in [start_idx..end_idx]
    sys_tags = (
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
    )

    results: List[dict] = []
    for s in sessions:
        pkg = s["package"]
        pid = s["pid"]
        pkg_low = pkg.lower()
        # Include small +/- 5 line margin around start/end for launch/teardown context
        lo = max(0, s["start_idx"] - 1)
        hi = min(len(all_lines) - 1, s["end_idx"] + 1)
        sess_lines: List[str] = []
        err_cnt = 0
        for ln in all_lines[lo : hi + 1]:
            if "MessageExecutionMonitor" in ln:
                continue
            parts = ln.split()
            line_pid = parts[2] if len(parts) >= 5 else ""
            level = parts[4] if len(parts) >= 5 else ""
            if line_pid == pid or pkg_low in ln.lower() or any(t in ln for t in sys_tags):
                sess_lines.append(ln)
                if level in ("E", "F") or "FATAL" in ln or "Exception" in ln:
                    err_cnt += 1

        dur_sec = 0.0
        if s["start_sec"] >= 0 and s["end_sec"] >= 0:
            dur_sec = s["end_sec"] - s["start_sec"]
            if dur_sec < 0:
                dur_sec += 86400.0  # midnight wrap

        results.append(
            {
                "package": pkg,
                "pid": pid,
                "start_ts": s["start_ts"] or "Unknown",
                "end_ts": s["end_ts"] or "Unknown",
                "duration_str": _fmt_dur_hms(dur_sec),
                "line_count": len(sess_lines),
                "error_count": err_cnt,
                "is_skillveri": "skillveri" in pkg_low,
                "lines": sess_lines,
            }
        )

    # Newest sessions first
    results.reverse()
    return results


def scan_quest_app_sessions_adb(
    include_system: bool = False,
    progress_cb: Optional[Callable[[str], None]] = None,
) -> Tuple[List[dict], List[str]]:
    """
    Pull full logcat buffers from USB-connected Meta Quest and segment into per-app run sessions.
    Returns (sessions_list, all_raw_lines).
    """
    adb = ensure_adb(progress_cb=progress_cb)
    _ensure_quest_connected(adb)
    kwargs = _adb_run_kwargs()

    if progress_cb:
        progress_cb("Reading Quest logcat buffers & detecting app sessions...")

    res = subprocess.run(
        [adb, "logcat", "-d", "-b", "main", "-b", "system", "-b", "crash", "-v", "threadtime"],
        **kwargs,
        timeout=45,
    )
    all_lines = (res.stdout or "").splitlines()

    # Best-effort: bump Quest ring buffer to 16M so future sessions stay in memory longer
    try:
        subprocess.run([adb, "logcat", "-G", "16M"], **kwargs, timeout=5)
    except Exception:
        pass

    sessions = parse_app_sessions_from_logcat(all_lines, include_system=include_system)
    return sessions, all_lines
