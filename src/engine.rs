use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bytes::Bytes;
use chrono::{DateTime, Local, Timelike, Utc};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::process::Command;
use tokio::sync::{Mutex, RwLock, Semaphore, broadcast, watch};
use sysinfo::System;
use tracing::{info, warn};
use uuid::Uuid;

use crate::ai::AiDetector;
use crate::config::AppConfig;
use crate::db::Database;
use crate::drivers::{dvrip, onvif, resolve_camera_stream};
use crate::models::{
    Camera, CameraProtocol, CameraRuntimeStatus, CameraView, MotionEvent, PtzPreset,
    PtzRequest, RecordingEntry, RecordingMode, RtspTransport, StreamState, VirtualPtzState,
    mask_url_credentials,
};
use crate::motion::{
    MOTION_FRAME_BYTES, MOTION_HEIGHT, MOTION_WIDTH, MotionDetector, is_within_schedule,
};
use crate::mp4::{Fmp4Demuxer, MediaFragment, Mp4Event};

#[derive(Clone)]
pub struct AppState {
    pub config: AppConfig,
    pub db: Database,
    pub manager: Arc<CameraManager>,
    pub sys: Arc<Mutex<System>>,
    pub ffmpeg_available: bool,
    pub ffmpeg_version: String,
    pub h264_encoder: String,
    pub hevc_encoder: String,
    pub has_av1: bool,
    pub ai_available: bool,
    pub compress_sem: Arc<Semaphore>,
    pub started_at: Instant,
}

impl AppState {
    pub fn check_ffmpeg(ffmpeg_path: &str) -> (bool, String) {
        let mut cmd = std::process::Command::new(ffmpeg_path);
        crate::config::hide_console_std(&mut cmd);
        let out = cmd.arg("-version").output();
        match out {
            Ok(o) if o.status.success() => {
                let first = String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .next()
                    .unwrap_or("ffmpeg")
                    .to_string();
                (true, first)
            }
            _ => (false, "FFmpeg não encontrado no PATH".to_string()),
        }
    }

    pub fn detect_best_h264_encoder(ffmpeg_path: &str) -> String {
        for enc in ["h264_nvenc", "h264_qsv", "h264_amf", "h264_mf", "libx264"] {
            if Self::encoder_works(ffmpeg_path, enc) {
                return enc.to_string();
            }
        }
        "libx264".to_string()
    }

    pub fn detect_best_hevc_encoder(ffmpeg_path: &str) -> String {
        for enc in ["hevc_nvenc", "libx265"] {
            if Self::encoder_works(ffmpeg_path, enc) {
                return enc.to_string();
            }
        }
        "libx265".to_string()
    }

    pub fn encoder_works(ffmpeg_path: &str, enc: &str) -> bool {
        let mut cmd = std::process::Command::new(ffmpeg_path);
        crate::config::hide_console_std(&mut cmd);
        let status = cmd
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=256x256:d=0.1",
                "-c:v",
                enc,
                "-f",
                "null",
                "-",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        matches!(status, Ok(s) if s.success())
    }
}

pub async fn compress_mp4_in_place(
    ffmpeg_path: &str,
    path: &Path,
    preset: &str,
    hevc_encoder: &str,
    has_av1: bool,
) -> Option<u64> {
    let orig_size = tokio::fs::metadata(path).await.ok()?.len();
    let tmp_path = path.with_extension("compact.tmp.mp4");
    let mut cmd = Command::new(ffmpeg_path);
    crate::config::hide_console_tokio(&mut cmd);
    cmd.args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(path);

    match preset {
        "balanced" => {
            cmd.args(["-vf", "fps=10,scale='min(1280,iw)':-2"]);
            if hevc_encoder == "hevc_nvenc" {
                cmd.args([
                    "-c:v",
                    "hevc_nvenc",
                    "-preset",
                    "p4",
                    "-rc",
                    "vbr",
                    "-cq",
                    "36",
                    "-b:v",
                    "0",
                    "-tag:v",
                    "hvc1",
                ]);
            } else {
                cmd.args([
                    "-c:v", "libx265", "-preset", "fast", "-crf", "30", "-tag:v", "hvc1",
                ]);
            }
            cmd.args(["-c:a", "aac", "-b:a", "32k", "-ac", "1"]);
        }
        "max_av1" => {
            cmd.args(["-vf", "fps=5,scale='min(800,iw)':-2"]);
            if has_av1 {
                cmd.args(["-c:v", "libsvtav1", "-preset", "6", "-crf", "52"]);
            } else if hevc_encoder == "hevc_nvenc" {
                cmd.args([
                    "-c:v",
                    "hevc_nvenc",
                    "-preset",
                    "p5",
                    "-rc",
                    "vbr",
                    "-cq",
                    "42",
                    "-b:v",
                    "0",
                    "-tag:v",
                    "hvc1",
                ]);
            } else {
                cmd.args([
                    "-c:v", "libx265", "-preset", "medium", "-crf", "36", "-tag:v", "hvc1",
                ]);
            }
            cmd.args(["-c:a", "aac", "-b:a", "24k", "-ac", "1"]);
        }
        "max_hevc" => {
            cmd.args(["-vf", "fps=6,scale='min(800,iw)':-2"]);
            if hevc_encoder == "hevc_nvenc" {
                cmd.args([
                    "-c:v",
                    "hevc_nvenc",
                    "-preset",
                    "p5",
                    "-rc",
                    "vbr",
                    "-cq",
                    "42",
                    "-b:v",
                    "0",
                    "-tag:v",
                    "hvc1",
                ]);
            } else {
                cmd.args([
                    "-c:v", "libx265", "-preset", "medium", "-crf", "37", "-tag:v", "hvc1",
                ]);
            }
            cmd.args(["-c:a", "aac", "-b:a", "24k", "-ac", "1"]);
        }
        _ => {
            cmd.args(["-c", "copy"]);
        }
    }

    let status = cmd
        .args(["-movflags", "+faststart"])
        .arg(&tmp_path)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;

    if matches!(status, Ok(s) if s.success()) {
        if let Ok(meta) = tokio::fs::metadata(&tmp_path).await {
            let new_size = meta.len();
            let keep_new = new_size > 0 && (preset == "off" || new_size < orig_size);
            if keep_new && tokio::fs::rename(&tmp_path, path).await.is_ok() {
                return Some(new_size);
            }
        }
    }
    let _ = tokio::fs::remove_file(&tmp_path).await;
    None
}

pub fn apply_h264_encoder_args(cmd: &mut Command, encoder: &str) {
    match encoder {
        "h264_nvenc" => {
            cmd.args([
                "-c:v",
                "h264_nvenc",
                "-preset",
                "p2",
                "-tune",
                "ll",
                "-rc",
                "cbr",
                "-b:v",
                "2600k",
                "-maxrate",
                "3200k",
                "-bufsize",
                "1600k",
                "-g",
                "20",
                "-bf",
                "0",
                "-pix_fmt",
                "yuv420p",
            ]);
        }
        "h264_qsv" => {
            cmd.args([
                "-c:v",
                "h264_qsv",
                "-preset",
                "veryfast",
                "-b:v",
                "2600k",
                "-g",
                "20",
                "-bf",
                "0",
                "-pix_fmt",
                "nv12",
            ]);
        }
        "h264_amf" => {
            cmd.args([
                "-c:v",
                "h264_amf",
                "-usage",
                "ultralowlatency",
                "-b:v",
                "2600k",
                "-g",
                "20",
                "-bf",
                "0",
                "-pix_fmt",
                "yuv420p",
            ]);
        }
        "h264_mf" => {
            cmd.args([
                "-c:v",
                "h264_mf",
                "-b:v",
                "2600k",
                "-g",
                "20",
                "-pix_fmt",
                "yuv420p",
            ]);
        }
        _ => {
            cmd.args([
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-tune",
                "zerolatency",
                "-b:v",
                "2200k",
                "-maxrate",
                "2800k",
                "-bufsize",
                "1400k",
                "-g",
                "20",
                "-keyint_min",
                "20",
                "-sc_threshold",
                "0",
                "-bf",
                "0",
                "-pix_fmt",
                "yuv420p",
            ]);
        }
    }
}

pub struct CameraHandle {
    pub camera: RwLock<Camera>,
    pub status: RwLock<CameraRuntimeStatus>,
    pub init_segment: RwLock<Option<Bytes>>,
    pub codec_mime: RwLock<Option<String>>,
    pub gop_buffer: RwLock<VecDeque<MediaFragment>>,
    pub pre_buffer: RwLock<VecDeque<(Instant, MediaFragment)>>,
    pub live_tx: broadcast::Sender<Bytes>,
    pub snapshot: RwLock<Option<Bytes>>,
    pub viewers: AtomicUsize,
    pub manual_recording: AtomicBool,
    pub last_motion_unix_ms: AtomicU64,
    pub active_event_id: RwLock<Option<String>>,
    pub virtual_ptz: RwLock<VirtualPtzState>,
    stop_tx: watch::Sender<bool>,
}

impl CameraHandle {
    fn new(camera: Camera) -> (Self, watch::Receiver<bool>) {
        let (live_tx, _) = broadcast::channel(256);
        let (stop_tx, stop_rx) = watch::channel(false);
        let mut status = CameraRuntimeStatus::default();
        status.ptz_supported = camera.ptz_enabled
            || camera.protocol == CameraProtocol::Onvif
            || camera.protocol == CameraProtocol::Dvrip
            || camera.protocol == CameraProtocol::TestPattern;
        status.ptz_mode = match camera.protocol {
            CameraProtocol::Onvif => "onvif".to_string(),
            CameraProtocol::Dvrip => "dvrip".to_string(),
            CameraProtocol::TestPattern => "virtual".to_string(),
            _ if !camera.onvif_xaddr.trim().is_empty() => "onvif".to_string(),
            _ if camera.ptz_enabled => "virtual".to_string(),
            _ => "none".to_string(),
        };
        (
            Self {
                camera: RwLock::new(camera),
                status: RwLock::new(status),
                init_segment: RwLock::new(None),
                codec_mime: RwLock::new(None),
                gop_buffer: RwLock::new(VecDeque::with_capacity(16)),
                pre_buffer: RwLock::new(VecDeque::with_capacity(64)),
                live_tx,
                snapshot: RwLock::new(None),
                viewers: AtomicUsize::new(0),
                manual_recording: AtomicBool::new(false),
                last_motion_unix_ms: AtomicU64::new(0),
                active_event_id: RwLock::new(None),
                virtual_ptz: RwLock::new(VirtualPtzState::default()),
                stop_tx,
            },
            stop_rx,
        )
    }

    pub async fn status_snapshot(&self) -> CameraRuntimeStatus {
        let mut st = self.status.read().await.clone();
        st.viewers = self.viewers.load(Ordering::Relaxed);
        st.virtual_ptz = self.virtual_ptz.read().await.clone();
        st.has_snapshot = self.snapshot.read().await.is_some();
        if let Some(ref s_at) = st.started_at {
            if let Ok(dt) = DateTime::parse_from_rfc3339(s_at) {
                st.uptime_secs = (Utc::now() - dt.with_timezone(&Utc)).num_seconds().max(0) as u64;
            }
        }
        st
    }
}

pub struct CameraManager {
    config: AppConfig,
    db: Database,
    hevc_encoder: String,
    has_av1: bool,
    compress_sem: Arc<Semaphore>,
    ai: AiDetector,
    handles: RwLock<HashMap<String, Arc<CameraHandle>>>,
}

impl CameraManager {
    pub fn new(
        config: AppConfig,
        db: Database,
        hevc_encoder: String,
        has_av1: bool,
        compress_sem: Arc<Semaphore>,
        ai: AiDetector,
    ) -> Self {
        Self {
            config,
            db,
            hevc_encoder,
            has_av1,
            compress_sem,
            ai,
            handles: RwLock::new(HashMap::new()),
        }
    }

    pub async fn start_all_from_db(self: &Arc<Self>) {
        if let Ok(cams) = self.db.list_cameras() {
            for cam in cams {
                self.register_and_maybe_start(cam).await;
            }
        }
    }

    pub async fn register_and_maybe_start(self: &Arc<Self>, cam: Camera) {
        let id = cam.id.clone();
        let enabled = cam.enabled;
        let (handle, stop_rx) = CameraHandle::new(cam);
        let handle = Arc::new(handle);
        {
            let mut map = self.handles.write().await;
            if let Some(old) = map.insert(id.clone(), handle.clone()) {
                let _ = old.stop_tx.send(true);
            }
        }
        if enabled {
            let mgr = self.clone();
            tokio::spawn(async move {
                mgr.run_camera_supervisor(handle, stop_rx).await;
            });
        }
    }

    pub async fn reload_camera(self: &Arc<Self>, cam: Camera) {
        self.stop_camera(&cam.id).await;
        self.register_and_maybe_start(cam).await;
    }

    pub async fn stop_camera(&self, id: &str) {
        let old = {
            let mut map = self.handles.write().await;
            map.remove(id)
        };
        if let Some(h) = old {
            let _ = h.stop_tx.send(true);
        }
    }

    pub async fn stop_all(&self) {
        let olds: Vec<Arc<CameraHandle>> = {
            let mut map = self.handles.write().await;
            map.drain().map(|(_, v)| v).collect()
        };
        for h in olds {
            let _ = h.stop_tx.send(true);
        }
    }

    pub async fn get_handle(&self, id: &str) -> Option<Arc<CameraHandle>> {
        self.handles.read().await.get(id).cloned()
    }

    pub async fn list_views(&self) -> Vec<CameraView> {
        let cams = self.db.list_cameras().unwrap_or_default();
        let handles = self.handles.read().await;
        let mut out = Vec::with_capacity(cams.len());
        for c in cams {
            let st = if let Some(h) = handles.get(&c.id) {
                h.status_snapshot().await
            } else {
                CameraRuntimeStatus::default()
            };
            out.push(c.to_view(st));
        }
        out
    }

    pub async fn counts(&self) -> (usize, usize, usize) {
        let handles = self.handles.read().await;
        let total = handles.len();
        let mut online = 0usize;
        let mut recording = 0usize;
        for h in handles.values() {
            let st = h.status.read().await;
            if st.state == StreamState::Online {
                online += 1;
            }
            if st.recording {
                recording += 1;
            }
        }
        (total, online, recording)
    }

    pub async fn trigger_manual_recording(&self, id: &str, start: bool) -> Result<bool, String> {
        let h = self
            .get_handle(id)
            .await
            .ok_or_else(|| "Câmera não encontrada ou desligada.".to_string())?;
        h.manual_recording.store(start, Ordering::SeqCst);
        Ok(start)
    }

    pub async fn execute_ptz(&self, cam: &Camera, req: PtzRequest) -> Result<serde_json::Value, String> {
        let handle = self.get_handle(&cam.id).await;
        let effective_mode = if cam.protocol == CameraProtocol::Onvif
            || !cam.onvif_xaddr.trim().is_empty()
        {
            "onvif"
        } else if cam.protocol == CameraProtocol::Dvrip {
            "dvrip"
        } else if cam.protocol == CameraProtocol::TestPattern || cam.ptz_enabled {
            "virtual"
        } else {
            return Err("PTZ não habilitado para esta câmera.".to_string());
        };

        match effective_mode {
            "onvif" => match req {
                PtzRequest::Move {
                    pan,
                    tilt,
                    zoom,
                    duration_ms,
                } => {
                    onvif::ptz_continuous_move(cam, pan, tilt, zoom, duration_ms).await?;
                    Ok(serde_json::json!({ "ok": true, "mode": "onvif" }))
                }
                PtzRequest::Stop => {
                    onvif::ptz_stop(cam).await?;
                    Ok(serde_json::json!({ "ok": true, "mode": "onvif" }))
                }
                PtzRequest::GotoPreset { token } => {
                    onvif::ptz_goto_preset(cam, &token).await?;
                    Ok(serde_json::json!({ "ok": true, "mode": "onvif" }))
                }
                PtzRequest::SetPreset { name } => {
                    let token = onvif::ptz_set_preset(cam, &name).await?;
                    Ok(serde_json::json!({ "ok": true, "mode": "onvif", "token": token }))
                }
                PtzRequest::RemovePreset { token } => {
                    onvif::ptz_remove_preset(cam, &token).await?;
                    Ok(serde_json::json!({ "ok": true, "mode": "onvif" }))
                }
                PtzRequest::Home => {
                    onvif::ptz_goto_home(cam).await?;
                    Ok(serde_json::json!({ "ok": true, "mode": "onvif" }))
                }
            },
            "dvrip" => match req {
                PtzRequest::Move {
                    pan,
                    tilt,
                    zoom,
                    duration_ms,
                } => {
                    let cmd = if zoom.abs() > 0.01 && zoom > 0.0 {
                        "ZoomTile"
                    } else if zoom.abs() > 0.01 && zoom < 0.0 {
                        "ZoomWide"
                    } else if pan < -0.01 && tilt > 0.01 {
                        "DirectionLeftUp"
                    } else if pan > 0.01 && tilt > 0.01 {
                        "DirectionRightUp"
                    } else if pan < -0.01 && tilt < -0.01 {
                        "DirectionLeftDown"
                    } else if pan > 0.01 && tilt < -0.01 {
                        "DirectionRightDown"
                    } else if pan < -0.01 {
                        "DirectionLeft"
                    } else if pan > 0.01 {
                        "DirectionRight"
                    } else if tilt > 0.01 {
                        "DirectionUp"
                    } else if tilt < -0.01 {
                        "DirectionDown"
                    } else {
                        return Ok(serde_json::json!({ "ok": true, "mode": "dvrip" }));
                    };
                    let mag = pan.abs().max(tilt.abs()).max(zoom.abs()).clamp(0.05, 1.0);
                    let step = (mag * 8.0).round().clamp(1.0, 8.0) as i64;
                    let dur = duration_ms.clamp(80, 3000);
                    dvrip::ptz_command(cam, cmd, -1, step, true, dur).await?;
                    Ok(serde_json::json!({
                        "ok": true,
                        "mode": "dvrip",
                        "command": cmd,
                        "step": step,
                        "duration_ms": dur
                    }))
                }
                PtzRequest::Stop => {
                    dvrip::ptz_command(cam, "DirectionUp", -1, 0, false, 0).await?;
                    Ok(serde_json::json!({ "ok": true, "mode": "dvrip" }))
                }
                PtzRequest::GotoPreset { token } => {
                    let idx: i64 = token.parse().unwrap_or(1);
                    dvrip::ptz_command(cam, "GotoPreset", idx, 0, false, 0).await?;
                    Ok(serde_json::json!({ "ok": true, "mode": "dvrip" }))
                }
                PtzRequest::SetPreset { name } => {
                    let existing = self.db.list_local_presets(&cam.id).unwrap_or_default();
                    let next_num = existing.len() as i64 + 1;
                    dvrip::ptz_command(cam, "SetPreset", next_num, 0, false, 0).await?;
                    let tok = next_num.to_string();
                    let _ = self
                        .db
                        .save_local_preset(&cam.id, &tok, &name, 0.0, 0.0, 1.0);
                    Ok(serde_json::json!({ "ok": true, "mode": "dvrip", "token": tok }))
                }
                PtzRequest::RemovePreset { token } => {
                    let idx: i64 = token.parse().unwrap_or(1);
                    dvrip::ptz_command(cam, "ClearPreset", idx, 0, false, 0).await?;
                    let _ = self.db.delete_local_preset(&cam.id, &token);
                    Ok(serde_json::json!({ "ok": true, "mode": "dvrip" }))
                }
                PtzRequest::Home => {
                    dvrip::ptz_command(cam, "GotoPreset", 1, 0, false, 0).await?;
                    Ok(serde_json::json!({ "ok": true, "mode": "dvrip" }))
                }
            },
            _ => {
                // Virtual digital PTZ (used for test_pattern and fixed cameras with digital zoom enabled)
                let h = handle.ok_or_else(|| "Câmera offline.".to_string())?;
                match req {
                    PtzRequest::Move {
                        pan, tilt, zoom, ..
                    } => {
                        let mut vp = h.virtual_ptz.write().await;
                        vp.zoom = (vp.zoom + zoom * 0.25).clamp(1.0, 4.0);
                        vp.pan = (vp.pan + pan * 0.15).clamp(-1.0, 1.0);
                        vp.tilt = (vp.tilt + tilt * 0.15).clamp(-1.0, 1.0);
                        Ok(serde_json::json!({ "ok": true, "mode": "virtual", "state": *vp }))
                    }
                    PtzRequest::Stop => {
                        let vp = h.virtual_ptz.read().await.clone();
                        Ok(serde_json::json!({ "ok": true, "mode": "virtual", "state": vp }))
                    }
                    PtzRequest::Home => {
                        let mut vp = h.virtual_ptz.write().await;
                        *vp = VirtualPtzState::default();
                        Ok(serde_json::json!({ "ok": true, "mode": "virtual", "state": *vp }))
                    }
                    PtzRequest::SetPreset { name } => {
                        let vp = h.virtual_ptz.read().await.clone();
                        let existing = self.db.list_local_presets(&cam.id).unwrap_or_default();
                        let tok = (existing.len() + 1).to_string();
                        let _ = self
                            .db
                            .save_local_preset(&cam.id, &tok, &name, vp.pan, vp.tilt, vp.zoom);
                        Ok(serde_json::json!({ "ok": true, "mode": "virtual", "token": tok }))
                    }
                    PtzRequest::GotoPreset { token } => {
                        let presets = self.db.list_local_presets(&cam.id).unwrap_or_default();
                        if let Some((_, pan, tilt, zoom)) =
                            presets.into_iter().find(|(p, _, _, _)| p.token == token)
                        {
                            let mut vp = h.virtual_ptz.write().await;
                            *vp = VirtualPtzState { pan, tilt, zoom };
                            return Ok(
                                serde_json::json!({ "ok": true, "mode": "virtual", "state": *vp }),
                            );
                        }
                        Err("Preset não encontrado.".to_string())
                    }
                    PtzRequest::RemovePreset { token } => {
                        let _ = self.db.delete_local_preset(&cam.id, &token);
                        Ok(serde_json::json!({ "ok": true, "mode": "virtual" }))
                    }
                }
            }
        }
    }

    pub async fn get_ptz_presets(&self, cam: &Camera) -> Result<Vec<PtzPreset>, String> {
        if cam.protocol == CameraProtocol::Onvif || !cam.onvif_xaddr.trim().is_empty() {
            if let Ok(list) = onvif::ptz_get_presets(cam).await {
                return Ok(list);
            }
        }
        Ok(self
            .db
            .list_local_presets(&cam.id)
            .unwrap_or_default()
            .into_iter()
            .map(|(p, _, _, _)| p)
            .collect())
    }

    async fn run_camera_supervisor(
        self: Arc<Self>,
        handle: Arc<CameraHandle>,
        mut stop_rx: watch::Receiver<bool>,
    ) {
        let mut backoff_secs = 2u64;
        let mut first = true;
        let mut allow_substream = true;

        loop {
            if *stop_rx.borrow() {
                break;
            }
            let camera = handle.camera.read().await.clone();
            if !camera.enabled {
                let mut st = handle.status.write().await;
                st.state = StreamState::Offline;
                st.recording = false;
                break;
            }

            {
                let mut st = handle.status.write().await;
                st.state = StreamState::Connecting;
                if !first {
                    st.reconnect_count = st.reconnect_count.saturating_add(1);
                }
            }
            first = false;

            let result = self
                .run_single_session(&camera, &handle, &mut stop_rx, &mut allow_substream)
                .await;

            {
                let mut st = handle.status.write().await;
                st.recording = false;
                st.active_recording_id = None;
                st.bitrate_kbps = 0;
                st.motion_active = false;
                if *stop_rx.borrow() {
                    st.state = StreamState::Offline;
                    break;
                }
                match result {
                    Ok(()) => {
                        st.state = StreamState::Offline;
                    }
                    Err(err) => {
                        warn!(camera = %camera.name, error = %err, "Camera session ended");
                        st.state = StreamState::Error;
                        st.last_error = Some(err);
                    }
                }
            }

            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                _ = stop_rx.changed() => {
                    if *stop_rx.borrow() {
                        break;
                    }
                }
            }
            backoff_secs = (backoff_secs * 2).min(20);
        }
    }

    async fn run_single_session(
        &self,
        camera: &Camera,
        handle: &Arc<CameraHandle>,
        stop_rx: &mut watch::Receiver<bool>,
        allow_substream: &mut bool,
    ) -> Result<(), String> {
        let resolved = resolve_camera_stream(camera).await?;
        let use_substream = *allow_substream
            && resolved.sub_url.is_some()
            && !resolved.is_test_pattern;
        {
            let mut st = handle.status.write().await;
            st.ptz_supported = resolved.ptz_supported;
            st.ptz_mode = resolved.ptz_mode.clone();
            st.active_stream_url_masked = if resolved.is_test_pattern {
                "synthetic://testsrc2 (1280x720@15)".to_string()
            } else {
                mask_url_credentials(&resolved.main_url)
            };
        }

        // Prepare local TCP loopback listeners for zero-extra-RTSP-connection motion & snapshot feeds
        let motion_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| format!("Falha ao abrir porta local de movimento: {e}"))?;
        let motion_port = motion_listener
            .local_addr()
            .map_err(|e| e.to_string())?
            .port();

        let snap_listener = TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| format!("Falha ao abrir porta local de snapshot: {e}"))?;
        let snap_port = snap_listener
            .local_addr()
            .map_err(|e| e.to_string())?
            .port();

        // Spawn motion detection task (with Opcao 1 filters + Opcao 2 YOLOv8n AI verification)
        let db_motion = self.db.clone();
        let cam_motion = camera.clone();
        let handle_motion = handle.clone();
        let snap_dir_motion = self.config.snapshots_dir.clone();
        let ai_motion = self.ai.clone();
        let mut stop_motion = stop_rx.clone();
        let motion_task = tokio::spawn(async move {
            let accept_res = tokio::select! {
                r = motion_listener.accept() => r.ok(),
                _ = stop_motion.changed() => None,
            };
            let Some((mut sock, _)) = accept_res else {
                return;
            };
            let mut detector = MotionDetector::new(MOTION_WIDTH, MOTION_HEIGHT);
            let mut frame = vec![0u8; MOTION_FRAME_BYTES];
            let mut last_event_at: Option<Instant> = None;
            let mut last_ai_check: Option<Instant> = None;

            loop {
                let read_res = tokio::select! {
                    r = sock.read_exact(&mut frame) => r,
                    _ = stop_motion.changed() => {
                        if *stop_motion.borrow() { break; }
                        continue;
                    }
                };
                if read_res.is_err() {
                    break;
                }
                let live_cfg = handle_motion.camera.read().await.motion.clone();
                let local_now = Local::now();
                let in_sched = is_within_schedule(&live_cfg, local_now.hour(), local_now.minute());
                let res = detector.analyze(&frame, &live_cfg);

                if res.triggered && in_sched {
                    let should_ai = live_cfg.ai_enabled && ai_motion.is_available();
                    let mut detected_labels: Vec<String> = Vec::new();
                    let mut pre_saved_snap: Option<String> = None;

                    if should_ai {
                        let throttled = last_ai_check
                            .map(|t| t.elapsed() < Duration::from_secs(2))
                            .unwrap_or(false);
                        if throttled {
                            continue;
                        }
                        last_ai_check = Some(Instant::now());
                        let Some(jpg) = handle_motion.snapshot.read().await.clone() else {
                            continue;
                        };
                        let fname = format!(
                            "evt_{}_{}.jpg",
                            slugify(&cam_motion.name),
                            Utc::now().format("%Y%m%d_%H%M%S_%3f")
                        );
                        let full = snap_dir_motion.join(&fname);
                        match ai_motion
                            .detect_jpeg(
                                &jpg,
                                &live_cfg.ai_classes,
                                live_cfg.ai_confidence,
                                live_cfg.zone.as_ref(),
                                &live_cfg.exclude_zones,
                                Some(&full),
                            )
                            .await
                        {
                            Ok(dets) if !dets.is_empty() => {
                                for d in dets {
                                    let entry = format!(
                                        "{} {}%",
                                        d.label,
                                        (d.confidence * 100.0).round() as i32
                                    );
                                    if !detected_labels.contains(&entry) {
                                        detected_labels.push(entry);
                                    }
                                }
                                if full.is_file() {
                                    pre_saved_snap = Some(fname);
                                }
                            }
                            Ok(_) => {
                                // Motion happened (e.g. car/tree) but not an allowed AI class -> ignore!
                                let last_ms =
                                    handle_motion.last_motion_unix_ms.load(Ordering::Relaxed);
                                let now_ms = Utc::now().timestamp_millis().max(0) as u64;
                                if now_ms.saturating_sub(last_ms) > 3500 {
                                    handle_motion.status.write().await.motion_active = false;
                                }
                                continue;
                            }
                            Err(_) => {
                                // Keep going gracefully with standard motion if AI sidecar temporarily failed
                            }
                        }
                    }

                    let now_ms = Utc::now().timestamp_millis().max(0) as u64;
                    handle_motion
                        .last_motion_unix_ms
                        .store(now_ms, Ordering::SeqCst);
                    let should_log = match last_event_at {
                        None => true,
                        Some(prev) => {
                            prev.elapsed() >= Duration::from_secs(live_cfg.cooldown_secs.max(2))
                        }
                    };
                    if should_log {
                        last_event_at = Some(Instant::now());
                        let ev_id = Uuid::new_v4().to_string();
                        let detected_at = Utc::now().to_rfc3339();
                        let snap_file = if pre_saved_snap.is_some() {
                            pre_saved_snap
                        } else if let Some(jpg) = handle_motion.snapshot.read().await.clone() {
                            let fname = format!(
                                "evt_{}_{}.jpg",
                                slugify(&cam_motion.name),
                                Utc::now().format("%Y%m%d_%H%M%S_%3f")
                            );
                            let full = snap_dir_motion.join(&fname);
                            if tokio::fs::write(&full, &jpg).await.is_ok() {
                                Some(fname)
                            } else {
                                None
                            }
                        } else {
                            None
                        };
                        let ev = MotionEvent {
                            id: ev_id.clone(),
                            camera_id: cam_motion.id.clone(),
                            camera_name: cam_motion.name.clone(),
                            detected_at: detected_at.clone(),
                            score: (res.score * 10.0).round() / 10.0,
                            area_percent: (res.area_percent * 10.0).round() / 10.0,
                            snapshot_file: snap_file,
                            recording_id: handle_motion
                                .status
                                .read()
                                .await
                                .active_recording_id
                                .clone(),
                            labels: detected_labels,
                        };
                        let _ = db_motion.insert_event(&ev);
                        *handle_motion.active_event_id.write().await = Some(ev_id);
                        let mut st = handle_motion.status.write().await;
                        st.motion_active = true;
                        st.last_motion_at = Some(detected_at);
                        st.last_motion_score = ev.score;
                    } else {
                        if let Some(unused) = pre_saved_snap {
                            let _ = tokio::fs::remove_file(snap_dir_motion.join(unused)).await;
                        }
                        let mut st = handle_motion.status.write().await;
                        st.motion_active = true;
                        st.last_motion_score = (res.score * 10.0).round() / 10.0;
                    }
                } else {
                    let last_ms = handle_motion.last_motion_unix_ms.load(Ordering::Relaxed);
                    let now_ms = Utc::now().timestamp_millis().max(0) as u64;
                    if now_ms.saturating_sub(last_ms) > 3500 {
                        handle_motion.status.write().await.motion_active = false;
                    }
                }
            }
        });

        // Spawn snapshot JPEG parser task (splits raw MJPEG stream on SOI FF D8 .. EOI FF D9)
        let handle_snap = handle.clone();
        let mut stop_snap = stop_rx.clone();
        let snap_task = tokio::spawn(async move {
            let accept_res = tokio::select! {
                r = snap_listener.accept() => r.ok(),
                _ = stop_snap.changed() => None,
            };
            let Some((mut sock, _)) = accept_res else {
                return;
            };
            let mut chunk = vec![0u8; 32 * 1024];
            let mut acc = Vec::<u8>::with_capacity(64 * 1024);

            loop {
                let n = tokio::select! {
                    r = sock.read(&mut chunk) => match r {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    },
                    _ = stop_snap.changed() => {
                        if *stop_snap.borrow() { break; }
                        continue;
                    }
                };
                acc.extend_from_slice(&chunk[..n]);
                if acc.len() > 4 * 1024 * 1024 {
                    acc.clear();
                    continue;
                }
                while let Some(soi) = find_marker(&acc, 0xFF, 0xD8, 0) {
                    if let Some(eoi_start) = find_marker(&acc, 0xFF, 0xD9, soi + 2) {
                        let eoi_end = eoi_start + 2;
                        let jpg = Bytes::copy_from_slice(&acc[soi..eoi_end]);
                        *handle_snap.snapshot.write().await = Some(jpg);
                        acc.drain(..eoi_end);
                    } else {
                        if soi > 0 {
                            acc.drain(..soi);
                        }
                        break;
                    }
                }
            }
        });

        // Build FFmpeg command (single RTSP session!)
        let mut cmd = Command::new(&self.config.ffmpeg_path);
        crate::config::hide_console_tokio(&mut cmd);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        cmd.args(["-hide_banner", "-loglevel", "warning", "-nostats"]);
        cmd.args([
            "-threads",
            "1",
            "-filter_threads",
            "1",
            "-filter_complex_threads",
            "1",
        ]);

        if resolved.is_test_pattern {
            cmd.args([
                "-re",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1280x720:rate=15",
            ]);
            if camera.audio_enabled {
                cmd.args([
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:sample_rate=48000",
                ]);
            }
        } else {
            if camera.rtsp_transport == RtspTransport::Tcp {
                cmd.args(["-rtsp_transport", "tcp"]);
            } else {
                cmd.args(["-rtsp_transport", "udp"]);
            }
            cmd.args([
                "-fflags",
                "+genpts+discardcorrupt",
                "-flags",
                "low_delay",
                "-timeout",
                "8000000",
                "-i",
                &resolved.main_url,
            ]);
        }

        // Output 1: fragmented MP4 on stdout (zero video re-encode for real cameras!)
        if resolved.is_test_pattern {
            cmd.args([
                "-map",
                "0:v:0",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-tune",
                "zerolatency",
                "-pix_fmt",
                "yuv420p",
                "-g",
                "15",
                "-keyint_min",
                "15",
                "-sc_threshold",
                "0",
                "-bf",
                "0",
                "-b:v",
                "900k",
            ]);
            if camera.audio_enabled {
                cmd.args([
                    "-map",
                    "1:a:0",
                    "-c:a",
                    "aac",
                    "-b:a",
                    "64k",
                    "-ac",
                    "1",
                    "-ar",
                    "48000",
                ]);
            } else {
                cmd.arg("-an");
            }
        } else {
            cmd.args(["-map", "0:v:0", "-c:v", "copy"]);
            if camera.audio_enabled {
                cmd.args([
                    "-map",
                    "0:a:0?",
                    "-c:a",
                    "aac",
                    "-b:a",
                    "64k",
                    "-ac",
                    "1",
                    "-ar",
                    "48000",
                ]);
            } else {
                cmd.arg("-an");
            }
        }
        cmd.args([
            "-f",
            "mp4",
            "-movflags",
            "frag_keyframe+empty_moov+default_base_moof",
            "-frag_duration",
            "100000",
            "-flush_packets",
            "1",
            "pipe:1",
        ]);

        // Output 2 & 3: motion grayscale + 1fps snapshot.
        // When a substream URL is available, offload decoding to a tiny second FFmpeg
        // so the main 2K/4K FFmpeg runs pure `-c:v copy` (dramatically lower RAM & CPU!).
        let sub_failed = Arc::new(AtomicBool::new(false));
        let mut sub_task: Option<tokio::task::JoinHandle<()>> = None;
        if use_substream {
            if let Some(sub_url) = resolved.sub_url.clone() {
                let ffmpeg_sub = self.config.ffmpeg_path.clone();
                let transport = camera.rtsp_transport;
                let mut stop_sub = stop_rx.clone();
                let sub_failed_c = sub_failed.clone();
                let cam_name_sub = camera.name.clone();
                sub_task = Some(tokio::spawn(async move {
                    let mut scmd = Command::new(&ffmpeg_sub);
                    crate::config::hide_console_tokio(&mut scmd);
                    scmd.stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .kill_on_drop(true);
                    scmd.args([
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-nostats",
                        "-threads",
                        "1",
                        "-filter_threads",
                        "1",
                        "-filter_complex_threads",
                        "1",
                        "-rtsp_transport",
                        if transport == RtspTransport::Tcp {
                            "tcp"
                        } else {
                            "udp"
                        },
                        "-fflags",
                        "+genpts+discardcorrupt",
                        "-flags",
                        "low_delay",
                        "-timeout",
                        "8000000",
                        "-i",
                        &sub_url,
                        "-map",
                        "0:v:0",
                        "-an",
                        "-vf",
                        &format!("fps=2,scale={MOTION_WIDTH}:{MOTION_HEIGHT}"),
                        "-pix_fmt",
                        "gray",
                        "-f",
                        "rawvideo",
                        &format!("tcp://127.0.0.1:{motion_port}"),
                        "-map",
                        "0:v:0",
                        "-an",
                        "-vf",
                        "fps=1,scale=640:-2",
                        "-c:v",
                        "mjpeg",
                        "-q:v",
                        "7",
                        "-f",
                        "mjpeg",
                        &format!("tcp://127.0.0.1:{snap_port}"),
                    ]);
                    let started = Instant::now();
                    let Ok(mut sc) = scmd.spawn() else {
                        sub_failed_c.store(true, Ordering::SeqCst);
                        return;
                    };
                    tokio::select! {
                        st = sc.wait() => {
                            if !matches!(st, Ok(s) if s.success()) && started.elapsed() < Duration::from_secs(12) {
                                warn!(camera = %cam_name_sub, "Substream indisponível; voltando para decode no stream principal.");
                                sub_failed_c.store(true, Ordering::SeqCst);
                            }
                        }
                        _ = stop_sub.changed() => {
                            let _ = sc.kill().await;
                            let _ = sc.wait().await;
                        }
                    }
                }));
                info!(camera = %camera.name, "Movimento/snapshot delegados ao substream leve (main em -c:v copy puro)");
            }
        } else {
            cmd.args([
                "-map",
                "0:v:0",
                "-an",
                "-vf",
                &format!("fps=2,scale={MOTION_WIDTH}:{MOTION_HEIGHT}"),
                "-pix_fmt",
                "gray",
                "-f",
                "rawvideo",
                &format!("tcp://127.0.0.1:{motion_port}"),
            ]);
            cmd.args([
                "-map",
                "0:v:0",
                "-an",
                "-vf",
                "fps=1,scale=640:-2",
                "-c:v",
                "mjpeg",
                "-q:v",
                "7",
                "-f",
                "mjpeg",
                &format!("tcp://127.0.0.1:{snap_port}"),
            ]);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Falha ao iniciar FFmpeg ({}): {e}", self.config.ffmpeg_path))?;

        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Falha ao capturar stdout do FFmpeg.".to_string())?;
        let stderr = child.stderr.take();

        // Capture stderr lines for clear diagnostic errors without leaking credentials
        let last_stderr = Arc::new(RwLock::new(String::new()));
        let last_stderr_clone = last_stderr.clone();
        let stderr_task = tokio::spawn(async move {
            if let Some(mut se) = stderr {
                let mut buf = vec![0u8; 4096];
                while let Ok(n) = se.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    let txt = String::from_utf8_lossy(&buf[..n]);
                    let safe = redact_passwords_in_log(&txt);
                    let mut guard = last_stderr_clone.write().await;
                    guard.push_str(&safe);
                    if guard.len() > 2048 {
                        let start = guard.len() - 1024;
                        guard.drain(..start);
                    }
                }
            }
        });

        info!(camera = %camera.name, protocol = %camera.protocol.as_str(), "Camera stream started");

        let mut demux = Fmp4Demuxer::new();
        let mut buf = vec![0u8; 64 * 1024];
        let mut recorder: Option<ActiveRecorder> = None;
        let mut bytes_window = 0u64;
        let mut bitrate_tick = Instant::now();
        let mut last_frame_at = Instant::now();

        let session_result: Result<(), String> = loop {
            if use_substream && sub_failed.load(Ordering::Relaxed) {
                *allow_substream = false;
                break Err("Substream falhou; reconectando em modo stream único.".to_string());
            }
            let read_res = tokio::select! {
                r = tokio::time::timeout(Duration::from_secs(15), stdout.read(&mut buf)) => r,
                _ = stop_rx.changed() => {
                    if *stop_rx.borrow() {
                        break Ok(());
                    }
                    continue;
                }
            };

            let n = match read_res {
                Ok(Ok(0)) => {
                    let msg = last_stderr.read().await.trim().to_string();
                    break Err(if msg.is_empty() {
                        "Stream encerrado pelo FFmpeg.".to_string()
                    } else {
                        msg
                    });
                }
                Ok(Ok(n)) => n,
                Ok(Err(e)) => break Err(format!("Erro lendo stream FFmpeg: {e}")),
                Err(_) => {
                    if last_frame_at.elapsed() >= Duration::from_secs(15) {
                        break Err("Sem dados de vídeo há 15 segundos (timeout).".to_string());
                    }
                    continue;
                }
            };

            last_frame_at = Instant::now();
            bytes_window += n as u64;
            if bitrate_tick.elapsed() >= Duration::from_secs(2) {
                let secs = bitrate_tick.elapsed().as_secs_f64().max(0.1);
                let kbps = ((bytes_window * 8) as f64 / 1000.0 / secs) as u64;
                handle.status.write().await.bitrate_kbps = kbps;
                bytes_window = 0;
                bitrate_tick = Instant::now();
            }

            for ev in demux.push(&buf[..n]) {
                match ev {
                    Mp4Event::Init { bytes, info } => {
                        *handle.init_segment.write().await = Some(bytes);
                        *handle.codec_mime.write().await = Some(info.mime_type.clone());
                        handle.gop_buffer.write().await.clear();
                        handle.pre_buffer.write().await.clear();

                        let mut st = handle.status.write().await;
                        st.state = StreamState::Online;
                        st.last_error = None;
                        st.video_codec = info.video_codec;
                        st.audio_codec = info.audio_codec;
                        st.has_audio = info.has_audio;
                        st.width = info.width;
                        st.height = info.height;
                        st.started_at = Some(Utc::now().to_rfc3339());
                    }
                    Mp4Event::Fragment(frag) => {
                        // Update GOP buffer for instant MSE join
                        {
                            let mut gop = handle.gop_buffer.write().await;
                            if frag.is_keyframe {
                                gop.clear();
                            }
                            if gop.len() < 150 {
                                gop.push_back(frag.clone());
                            }
                        }

                        // Update pre-buffer ring for motion-triggered recording (bounded by time, count, and bytes)
                        let live_cam = handle.camera.read().await.clone();
                        let pre_secs = live_cam.motion.pre_buffer_secs.clamp(2, 20);
                        {
                            const MAX_PRE_BYTES: usize = 16 * 1024 * 1024;
                            let mut pre = handle.pre_buffer.write().await;
                            let now = Instant::now();
                            pre.push_back((now, frag.clone()));
                            let cutoff = Duration::from_secs(pre_secs);
                            let mut total_bytes: usize =
                                pre.iter().map(|(_, f)| f.bytes.len()).sum();
                            while let Some((ts, _)) = pre.front() {
                                let should_drop = now.duration_since(*ts) > cutoff
                                    || pre.len() > 300
                                    || total_bytes > MAX_PRE_BYTES;
                                if should_drop {
                                    if let Some((_, f)) = pre.pop_front() {
                                        total_bytes = total_bytes.saturating_sub(f.bytes.len());
                                    }
                                } else {
                                    break;
                                }
                            }
                        }

                        // Broadcast to all connected MSE / MJPEG live viewers
                        let _ = handle.live_tx.send(frag.bytes.clone());

                        // Drive recording state machine
                        let manual = handle.manual_recording.load(Ordering::Relaxed);
                        let last_motion_ms = handle.last_motion_unix_ms.load(Ordering::Relaxed);
                        let now_ms = Utc::now().timestamp_millis().max(0) as u64;
                        let motion_recent = last_motion_ms > 0
                            && now_ms.saturating_sub(last_motion_ms)
                                <= live_cam.motion.post_record_secs.max(5) * 1000;

                        let should_record = manual
                            || match live_cam.record_mode {
                                RecordingMode::Continuous => true,
                                RecordingMode::Motion => motion_recent,
                                RecordingMode::Off => false,
                            };

                        if should_record {
                            let need_rotate = recorder.as_ref().is_some_and(|rec| {
                                frag.is_keyframe
                                    && rec.started_instant.elapsed()
                                        >= Duration::from_secs(live_cam.segment_secs.max(15))
                            });
                            if need_rotate {
                                if let Some(old_rec) = recorder.take() {
                                    old_rec
                                        .finish(
                                            &self.db,
                                            &self.config.ffmpeg_path,
                                            &self.hevc_encoder,
                                            self.has_av1,
                                            &self.compress_sem,
                                            &handle,
                                        )
                                        .await;
                                }
                            }
                            if recorder.is_none()
                                && (frag.is_keyframe
                                    || manual
                                    || live_cam.record_mode == RecordingMode::Motion)
                            {
                                let trig = if manual {
                                    "manual"
                                } else if live_cam.record_mode == RecordingMode::Motion {
                                    "motion"
                                } else {
                                    "continuous"
                                };
                                let use_pre = trig == "motion" && !need_rotate;
                                recorder = start_new_recorder(
                                    &self.config.recordings_dir,
                                    &self.db,
                                    &live_cam,
                                    &handle,
                                    trig,
                                    use_pre,
                                )
                                .await;
                                if let Some(ref rec) = recorder {
                                    if let Some(ev_id) =
                                        handle.active_event_id.read().await.clone()
                                    {
                                        let _ = self
                                            .db
                                            .attach_event_recording(&ev_id, &rec.entry.id);
                                    }
                                }
                            }

                            if let Some(ref mut rec) = recorder {
                                if let Err(e) = rec.write_fragment(&frag.bytes).await {
                                    warn!(camera = %live_cam.name, error = %e, "Recording write failed");
                                    recorder = None;
                                    handle.status.write().await.recording = false;
                                }
                            }
                        } else if let Some(rec) = recorder.take() {
                            rec.finish(
                                &self.db,
                                &self.config.ffmpeg_path,
                                &self.hevc_encoder,
                                self.has_av1,
                                &self.compress_sem,
                                &handle,
                            )
                            .await;
                        }
                    }
                }
            }
        };

        if let Some(rec) = recorder.take() {
            rec.finish(
                &self.db,
                &self.config.ffmpeg_path,
                &self.hevc_encoder,
                self.has_av1,
                &self.compress_sem,
                &handle,
            )
            .await;
        }
        if let Some(st) = sub_task {
            st.abort();
        }
        let _ = child.kill().await;
        let _ = child.wait().await;
        motion_task.abort();
        snap_task.abort();
        stderr_task.abort();

        session_result
    }
}

struct ActiveRecorder {
    entry: RecordingEntry,
    file: tokio::fs::File,
    started_instant: Instant,
    bytes_written: u64,
}

async fn start_new_recorder(
    recordings_dir: &Path,
    db: &Database,
    cam: &Camera,
    handle: &Arc<CameraHandle>,
    trigger: &str,
    flush_pre_buffer: bool,
) -> Option<ActiveRecorder> {
    let init = handle.init_segment.read().await.clone()?;
    let id = Uuid::new_v4().to_string();
    let short_id = &id[..8];
    let started_at = Utc::now();
    let slug = slugify(&cam.name);
    let filename = format!(
        "{slug}_{}_{short_id}.mp4",
        started_at.format("%Y%m%d_%H%M%S")
    );
    let full_path = recordings_dir.join(&filename);
    let mut file = tokio::fs::File::create(&full_path).await.ok()?;
    file.write_all(&init).await.ok()?;
    let mut bytes_written = init.len() as u64;

    if flush_pre_buffer {
        let pre = handle.pre_buffer.read().await;
        let mut started_key = false;
        for (_, frag) in pre.iter() {
            if !started_key {
                if frag.is_keyframe {
                    started_key = true;
                } else {
                    continue;
                }
            }
            if file.write_all(&frag.bytes).await.is_ok() {
                bytes_written += frag.bytes.len() as u64;
            }
        }
    }

    let entry = RecordingEntry {
        id: id.clone(),
        camera_id: cam.id.clone(),
        camera_name: cam.name.clone(),
        file_path: full_path.to_string_lossy().to_string(),
        filename,
        started_at: started_at.to_rfc3339(),
        ended_at: None,
        duration_secs: 0.0,
        size_bytes: bytes_written,
        trigger: trigger.to_string(),
        status: "recording".to_string(),
    };
    let _ = db.insert_recording(&entry);

    {
        let mut st = handle.status.write().await;
        st.recording = true;
        st.active_recording_id = Some(id);
    }

    Some(ActiveRecorder {
        entry,
        file,
        started_instant: Instant::now(),
        bytes_written,
    })
}

impl ActiveRecorder {
    async fn write_fragment(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.file.write_all(bytes).await?;
        self.bytes_written += bytes.len() as u64;
        Ok(())
    }

    async fn finish(
        mut self,
        db: &Database,
        ffmpeg_path: &str,
        hevc_encoder: &str,
        has_av1: bool,
        compress_sem: &Arc<Semaphore>,
        handle: &Arc<CameraHandle>,
    ) {
        let _ = self.file.flush().await;
        drop(self.file);
        let ended_at = Utc::now().to_rfc3339();
        let duration_secs = self.started_instant.elapsed().as_secs_f64();
        let path = PathBuf::from(&self.entry.file_path);

        let size_bytes = tokio::fs::metadata(&path)
            .await
            .map(|m| m.len())
            .unwrap_or(self.bytes_written);

        let _ = db.finalize_recording(&self.entry.id, &ended_at, duration_secs, size_bytes, "ready");

        {
            let mut st = handle.status.write().await;
            st.recording = false;
            if st.active_recording_id.as_deref() == Some(&self.entry.id) {
                st.active_recording_id = None;
            }
        }

        // Faststart + optional compression pass serialized via semaphore
        let db_bg = db.clone();
        let id_bg = self.entry.id.clone();
        let ended_bg = ended_at.clone();
        let ffmpeg_bg = ffmpeg_path.to_string();
        let hevc_bg = hevc_encoder.to_string();
        let sem_bg = compress_sem.clone();
        let preset = db.get_settings().unwrap_or_default().recording_compression;
        tokio::spawn(async move {
            let _permit = sem_bg.acquire().await;
            if let Some(new_size) =
                compress_mp4_in_place(&ffmpeg_bg, &path, &preset, &hevc_bg, has_av1).await
            {
                let _ = db_bg.finalize_recording(&id_bg, &ended_bg, duration_secs, new_size, "ready");
            }
        });
    }
}

pub async fn run_retention_loop(state: AppState) {
    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        let settings = state.db.get_settings().unwrap_or_default();
        let max_bytes = (settings.max_storage_gb.max(0.5) * 1024.0 * 1024.0 * 1024.0) as u64;
        let cutoff = Utc::now() - chrono::Duration::days(settings.retention_days.max(1) as i64);

        let recordings = state
            .db
            .list_recordings_oldest_first()
            .unwrap_or_default();
        let mut total_bytes: u64 = recordings.iter().map(|r| r.size_bytes).sum();

        for rec in recordings {
            let too_old = DateTime::parse_from_rfc3339(&rec.started_at)
                .map(|dt| dt.with_timezone(&Utc) < cutoff)
                .unwrap_or(false);
            let over_quota = total_bytes > max_bytes;
            if too_old || over_quota {
                if let Some((removed, snaps)) = state.db.delete_recording(&rec.id).ok().flatten() {
                    let _ = tokio::fs::remove_file(&removed.file_path).await;
                    for snap in snaps {
                        let safe = Path::new(&snap)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("");
                        if !safe.is_empty() && safe.ends_with(".jpg") {
                            let _ =
                                tokio::fs::remove_file(state.config.snapshots_dir.join(safe)).await;
                        }
                    }
                    total_bytes = total_bytes.saturating_sub(removed.size_bytes);
                }
            } else {
                break;
            }
        }

        if let Ok(old_snaps) = state.db.prune_old_events(&cutoff.to_rfc3339()) {
            for snap in old_snaps {
                let safe = Path::new(&snap)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                if !safe.is_empty() {
                    let _ = tokio::fs::remove_file(state.config.snapshots_dir.join(safe)).await;
                }
            }
        }

        if let Ok(orphan_snaps) = state.db.prune_orphaned_events() {
            for snap in orphan_snaps {
                let safe = Path::new(&snap)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("");
                if !safe.is_empty() && safe.ends_with(".jpg") {
                    let _ = tokio::fs::remove_file(state.config.snapshots_dir.join(safe)).await;
                }
            }
        }
    }
}

pub fn slugify(name: &str) -> String {
    let mut s = String::with_capacity(name.len());
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.ends_with('_') {
            s.push('_');
        }
    }
    let trimmed = s.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "cam".to_string()
    } else if trimmed.len() > 28 {
        trimmed[..28].to_string()
    } else {
        trimmed
    }
}

fn find_marker(data: &[u8], first: u8, second: u8, start: usize) -> Option<usize> {
    if data.len() < start + 2 {
        return None;
    }
    for i in start..data.len() - 1 {
        if data[i] == first && data[i + 1] == second {
            return Some(i);
        }
    }
    None
}

fn redact_passwords_in_log(raw: &str) -> String {
    let mut out = raw.to_string();
    if let Some(pos) = out.find("://") {
        let after = pos + 3;
        if let Some(at) = out[after..].find('@') {
            let creds = &out[after..after + at];
            if let Some(colon) = creds.find(':') {
                let start = after + colon + 1;
                let end = after + at;
                out.replace_range(start..end, "****");
            }
        }
    }
    out
}
