use std::io::SeekFrom;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::body::Body;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::Utc;
use futures_util::stream;
use serde::Deserialize;
use serde_json::json;
use sysinfo::{Disks, Pid};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::sync::broadcast::error::RecvError;
use tower_http::cors::CorsLayer;
use uuid::Uuid;

use crate::drivers::{dvrip, onvif};
use crate::engine::{AppState, CameraHandle, apply_h264_encoder_args, compress_mp4_in_place};
use crate::models::{
    AppSettings, Camera, CameraInput, PtzRequest, SystemStats, mask_url_credentials,
};
use crate::mp4::{Fmp4Demuxer, Mp4Event};

const INDEX_HTML: &str = include_str!("../web/index.html");
const STYLES_CSS: &str = include_str!("../web/styles.css");
const APP_JS: &str = include_str!("../web/app.js");
const FAVICON_ICO: &[u8] = include_bytes!("../assets/sentinela.ico");
const ICON_PNG: &[u8] = include_bytes!("../assets/icon-256.png");

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/system/stats", get(get_system_stats))
        .route("/settings", get(get_settings).put(update_settings))
        .route("/discover", post(discover_devices))
        .route("/probe/onvif", post(probe_onvif))
        .route("/probe/dvrip", post(probe_dvrip))
        .route("/cameras", get(list_cameras).post(create_camera))
        .route(
            "/cameras/{id}",
            get(get_camera).put(update_camera).delete(delete_camera),
        )
        .route("/cameras/{id}/restart", post(restart_camera))
        .route("/cameras/{id}/record/start", post(start_manual_record))
        .route("/cameras/{id}/record/stop", post(stop_manual_record))
        .route("/cameras/{id}/live/ws", get(live_ws))
        .route("/cameras/{id}/live/h264/ws", get(live_h264_ws))
        .route("/cameras/{id}/live/mjpeg", get(live_mjpeg))
        .route("/cameras/{id}/snapshot.jpg", get(camera_snapshot))
        .route("/cameras/{id}/ptz", post(ptz_control))
        .route("/cameras/{id}/ptz/presets", get(ptz_list_presets))
        .route("/cameras/{id}/talk", post(two_way_audio_talk))
        .route("/recordings", get(list_recordings))
        .route("/recordings/compact", post(compact_existing_recordings))
        .route("/recordings/bulk-delete", post(bulk_delete_recordings))
        .route("/recordings/{id}", delete(delete_recording))
        .route("/recordings/{id}/file", get(stream_recording_file))
        .route("/events", get(list_events))
        .route("/events/bulk-delete", post(bulk_delete_events))
        .route("/events/clear", post(clear_events_handler))
        .route("/events/{id}", delete(delete_event_handler))
        .route("/events/{filename}/snapshot", get(event_snapshot))
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            auth_middleware,
        ));

    Router::new()
        .route("/", get(serve_index))
        .route("/styles.css", get(serve_css))
        .route("/app.js", get(serve_js))
        .route("/favicon.ico", get(serve_favicon))
        .route("/icon.png", get(serve_icon_png))
        .route("/health", get(health_check))
        .nest("/api", api)
        .layer(CorsLayer::permissive())
        .with_state(state)
}

async fn auth_middleware(
    State(state): State<AppState>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if let Some(ref expected) = state.config.api_token {
        let header_ok = req
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.strip_prefix("Bearer "))
            .map(|t| t == expected)
            .unwrap_or(false);
        let query_ok = req
            .uri()
            .query()
            .map(|q| {
                q.split('&')
                    .filter_map(|kv| kv.split_once('='))
                    .any(|(k, v)| k == "token" && v == expected)
            })
            .unwrap_or(false);
        if !header_ok && !query_ok {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "Token inválido ou ausente." })),
            )
                .into_response();
        }
    }
    next.run(req).await
}

async fn serve_index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn serve_css() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        STYLES_CSS,
    )
}

async fn serve_js() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        APP_JS,
    )
}

async fn serve_favicon() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "image/x-icon"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        FAVICON_ICO,
    )
}

async fn serve_icon_png() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        ICON_PNG,
    )
}

async fn health_check() -> Json<serde_json::Value> {
    Json(json!({ "status": "ok", "service": "sentinela" }))
}

fn api_error(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

async fn get_system_stats(State(state): State<AppState>) -> Json<SystemStats> {
    let pid = Pid::from_u32(std::process::id());
    let (cpu_percent, memory_used_mb, memory_total_mb, process_memory_mb) = {
        let mut sys = state.sys.lock().await;
        sys.refresh_cpu_usage();
        sys.refresh_memory();
        sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
        let pm = sys
            .process(pid)
            .map(|p| p.memory() / (1024 * 1024))
            .unwrap_or(0);
        (
            (sys.global_cpu_usage() * 10.0).round() / 10.0,
            sys.used_memory() / (1024 * 1024),
            sys.total_memory() / (1024 * 1024),
            pm,
        )
    };

    let disks = Disks::new_with_refreshed_list();
    let rec_dir = std::fs::canonicalize(&state.config.recordings_dir)
        .unwrap_or_else(|_| state.config.recordings_dir.clone());
    let mut best_disk_total = 0u64;
    let mut best_disk_used = 0u64;
    let mut best_mount_len = 0usize;
    for d in disks.list() {
        let mount = d.mount_point();
        let mount_len = mount.as_os_str().len();
        if rec_dir.starts_with(mount) && mount_len >= best_mount_len {
            best_mount_len = mount_len;
            best_disk_total = d.total_space();
            best_disk_used = d.total_space().saturating_sub(d.available_space());
        }
    }
    if best_disk_total == 0 {
        if let Some(d) = disks.list().first() {
            best_disk_total = d.total_space();
            best_disk_used = d.total_space().saturating_sub(d.available_space());
        }
    }

    let (recordings_bytes, recordings_count, events_count) =
        state.db.storage_summary().unwrap_or((0, 0, 0));
    let (cameras_total, cameras_online, cameras_recording) = state.manager.counts().await;

    Json(SystemStats {
        cpu_percent,
        memory_used_mb,
        memory_total_mb,
        process_memory_mb,
        disk_used_gb: (best_disk_used as f64 / (1024.0 * 1024.0 * 1024.0) * 100.0).round() / 100.0,
        disk_total_gb: (best_disk_total as f64 / (1024.0 * 1024.0 * 1024.0) * 100.0).round()
            / 100.0,
        recordings_bytes,
        recordings_count,
        events_count,
        cameras_total,
        cameras_online,
        cameras_recording,
        ffmpeg_available: state.ffmpeg_available,
        ffmpeg_version: state.ffmpeg_version.clone(),
        live_h264_encoder: state.h264_encoder.clone(),
        ai_available: state.ai_available,
        app_uptime_secs: state.started_at.elapsed().as_secs(),
    })
}

async fn get_settings(State(state): State<AppState>) -> Json<AppSettings> {
    Json(state.db.get_settings().unwrap_or_default())
}

async fn update_settings(
    State(state): State<AppState>,
    Json(mut settings): Json<AppSettings>,
) -> Response {
    settings.max_storage_gb = settings.max_storage_gb.max(0.5);
    settings.retention_days = settings.retention_days.max(1);
    settings.default_segment_secs = settings.default_segment_secs.clamp(15, 600);
    if !matches!(
        settings.recording_compression.as_str(),
        "off" | "balanced" | "max_av1" | "max_hevc"
    ) {
        settings.recording_compression = "max_av1".to_string();
    }
    if let Err(e) = state.db.save_settings(&settings) {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    Json(settings).into_response()
}

async fn compact_existing_recordings(State(state): State<AppState>) -> Response {
    let preset = state.db.get_settings().unwrap_or_default().recording_compression;
    if preset == "off" {
        return api_error(
            StatusCode::BAD_REQUEST,
            "Selecione um modo de compactação antes de compactar as gravações antigas.",
        );
    }
    let recs = state
        .db
        .list_recordings_oldest_first()
        .unwrap_or_default();
    let count = recs.len();
    let db = state.db.clone();
    let ffmpeg = state.config.ffmpeg_path.clone();
    let hevc_enc = state.hevc_encoder.clone();
    let has_av1 = state.has_av1;
    let sem = state.compress_sem.clone();
    let rec_dir = state.config.recordings_dir.clone();
    let preset_bg = preset.clone();

    tokio::spawn(async move {
        for r in recs {
            let p = Path::new(&r.file_path);
            if !is_path_inside_dir(p, &rec_dir) {
                continue;
            }
            let _permit = sem.acquire().await;
            if let Some(new_size) =
                compress_mp4_in_place(&ffmpeg, p, &preset_bg, &hevc_enc, has_av1).await
            {
                let ended = r.ended_at.unwrap_or_else(|| Utc::now().to_rfc3339());
                let _ = db.finalize_recording(&r.id, &ended, r.duration_secs, new_size, "ready");
            }
        }
    });

    Json(json!({ "ok": true, "queued": count, "preset": preset })).into_response()
}

#[derive(Deserialize)]
struct DiscoverBody {
    #[serde(default = "default_true")]
    scan_lan: bool,
}
fn default_true() -> bool {
    true
}

async fn discover_devices(Json(body): Json<DiscoverBody>) -> Response {
    let found = onvif::discover_cameras(body.scan_lan).await;
    Json(json!({ "devices": found })).into_response()
}

#[derive(Deserialize)]
struct OnvifProbeBody {
    xaddr: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
    #[serde(default)]
    profile_token: String,
}

async fn probe_onvif(Json(body): Json<OnvifProbeBody>) -> Response {
    let pref = if body.profile_token.trim().is_empty() {
        None
    } else {
        Some(body.profile_token.as_str())
    };
    match onvif::probe_device(body.xaddr.trim(), &body.username, &body.password, pref).await {
        Ok(mut res) => {
            res.main_rtsp_url = res.main_rtsp_url.map(|u| mask_url_credentials(&u));
            res.sub_rtsp_url = res.sub_rtsp_url.map(|u| mask_url_credentials(&u));
            res.snapshot_url = res.snapshot_url.map(|u| mask_url_credentials(&u));
            Json(res).into_response()
        }
        Err(e) => api_error(StatusCode::BAD_REQUEST, e),
    }
}

#[derive(Deserialize)]
struct DvripProbeBody {
    host: String,
    #[serde(default = "default_dvrip_port")]
    port: u16,
    #[serde(default)]
    username: String,
    #[serde(default)]
    password: String,
}
fn default_dvrip_port() -> u16 {
    34567
}

async fn probe_dvrip(Json(body): Json<DvripProbeBody>) -> Response {
    let host = body.host.trim();
    if host.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "Informe o IP/host da câmera.");
    }
    match dvrip::probe_rtsp_port(host, body.port, &body.username, &body.password).await {
        Ok(rtsp_port) => {
            let sys_info = dvrip::probe_device_info(host, body.port, &body.username, &body.password)
                .await
                .ok();
            let rtsp_masked = mask_url_credentials(&dvrip::build_xmeye_rtsp_url(
                host,
                rtsp_port,
                &body.username,
                &body.password,
                1,
                0,
            ));
            Json(json!({
                "ok": true,
                "rtsp_port": rtsp_port,
                "suggested_main_rtsp": rtsp_masked,
                "system_info": sys_info,
            }))
            .into_response()
        }
        Err(e) => api_error(StatusCode::BAD_REQUEST, e),
    }
}

async fn list_cameras(State(state): State<AppState>) -> Response {
    Json(state.manager.list_views().await).into_response()
}

async fn get_camera(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> Response {
    let Ok(Some(cam)) = state.db.get_camera(&id) else {
        return api_error(StatusCode::NOT_FOUND, "Câmera não encontrada.");
    };
    let status = if let Some(h) = state.manager.get_handle(&id).await {
        h.status_snapshot().await
    } else {
        Default::default()
    };
    Json(cam.to_view(status)).into_response()
}

async fn create_camera(
    State(state): State<AppState>,
    Json(input): Json<CameraInput>,
) -> Response {
    if input.name.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "O nome da câmera é obrigatório.");
    }
    let cam = Camera {
        id: Uuid::new_v4().to_string(),
        name: input.name.trim().to_string(),
        protocol: input.protocol,
        host: input.host.trim().to_string(),
        port: input.port,
        username: input.username.trim().to_string(),
        password: input.password.unwrap_or_default(),
        channel: input.channel.max(1),
        rtsp_url: input.rtsp_url.trim().to_string(),
        substream_url: input.substream_url.trim().to_string(),
        onvif_xaddr: input.onvif_xaddr.trim().to_string(),
        onvif_profile_token: input.onvif_profile_token.trim().to_string(),
        p2p_cloud_id: input.p2p_cloud_id.trim().to_string(),
        rtsp_transport: input.rtsp_transport,
        audio_enabled: input.audio_enabled,
        record_mode: input.record_mode,
        segment_secs: input.segment_secs.clamp(15, 600),
        ptz_enabled: input.ptz_enabled,
        motion: input.motion,
        enabled: input.enabled,
        sort_order: input.sort_order,
        created_at: Utc::now().to_rfc3339(),
    };
    if let Err(e) = state.db.upsert_camera(&cam) {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    state.manager.register_and_maybe_start(cam.clone()).await;
    let status = if let Some(h) = state.manager.get_handle(&cam.id).await {
        h.status_snapshot().await
    } else {
        Default::default()
    };
    (StatusCode::CREATED, Json(cam.to_view(status))).into_response()
}

async fn update_camera(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(input): Json<CameraInput>,
) -> Response {
    let Ok(Some(existing)) = state.db.get_camera(&id) else {
        return api_error(StatusCode::NOT_FOUND, "Câmera não encontrada.");
    };
    // Preserve saved password when password field is omitted
    let password = input.password.unwrap_or(existing.password);
    let rtsp_url = if input.rtsp_url == "__KEEP__" {
        existing.rtsp_url
    } else {
        input.rtsp_url.trim().to_string()
    };
    let substream_url = if input.substream_url == "__KEEP__" {
        existing.substream_url
    } else {
        input.substream_url.trim().to_string()
    };
    let updated = Camera {
        id: existing.id,
        name: input.name.trim().to_string(),
        protocol: input.protocol,
        host: input.host.trim().to_string(),
        port: input.port,
        username: input.username.trim().to_string(),
        password,
        channel: input.channel.max(1),
        rtsp_url,
        substream_url,
        onvif_xaddr: input.onvif_xaddr.trim().to_string(),
        onvif_profile_token: input.onvif_profile_token.trim().to_string(),
        p2p_cloud_id: input.p2p_cloud_id.trim().to_string(),
        rtsp_transport: input.rtsp_transport,
        audio_enabled: input.audio_enabled,
        record_mode: input.record_mode,
        segment_secs: input.segment_secs.clamp(15, 600),
        ptz_enabled: input.ptz_enabled,
        motion: input.motion,
        enabled: input.enabled,
        sort_order: input.sort_order,
        created_at: existing.created_at,
    };
    if let Err(e) = state.db.upsert_camera(&updated) {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    state.manager.reload_camera(updated.clone()).await;
    let status = if let Some(h) = state.manager.get_handle(&updated.id).await {
        h.status_snapshot().await
    } else {
        Default::default()
    };
    Json(updated.to_view(status)).into_response()
}

async fn delete_camera(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> Response {
    state.manager.stop_camera(&id).await;
    match state.db.delete_camera(&id) {
        Ok(true) => Json(json!({ "ok": true })).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "Câmera não encontrada."),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn restart_camera(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> Response {
    let Ok(Some(cam)) = state.db.get_camera(&id) else {
        return api_error(StatusCode::NOT_FOUND, "Câmera não encontrada.");
    };
    state.manager.reload_camera(cam).await;
    Json(json!({ "ok": true })).into_response()
}

async fn start_manual_record(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    match state.manager.trigger_manual_recording(&id, true).await {
        Ok(_) => Json(json!({ "ok": true, "recording": true })).into_response(),
        Err(e) => api_error(StatusCode::BAD_REQUEST, e),
    }
}

async fn stop_manual_record(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    match state.manager.trigger_manual_recording(&id, false).await {
        Ok(_) => Json(json!({ "ok": true, "recording": false })).into_response(),
        Err(e) => api_error(StatusCode::BAD_REQUEST, e),
    }
}

async fn live_ws(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    ws: WebSocketUpgrade,
) -> Response {
    let Some(handle) = state.manager.get_handle(&id).await else {
        return api_error(StatusCode::NOT_FOUND, "Câmera não encontrada ou desligada.");
    };
    ws.on_upgrade(move |socket| handle_live_ws(socket, handle))
}

async fn handle_live_ws(mut socket: WebSocket, handle: std::sync::Arc<CameraHandle>) {
    handle.viewers.fetch_add(1, Ordering::Relaxed);
    let _guard = ViewerGuard(handle.clone());

    // Wait up to 8s for camera init segment if still connecting
    let mut waited = 0u32;
    let init = loop {
        if let Some(b) = handle.init_segment.read().await.clone() {
            break Some(b);
        }
        if waited >= 32 {
            break None;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        waited += 1;
    };

    let Some(init_bytes) = init else {
        let _ = socket
            .send(Message::Text(
                json!({ "type": "error", "message": "Câmera sem stream pronto ainda." })
                    .to_string()
                    .into(),
            ))
            .await;
        return;
    };

    let st = handle.status.read().await.clone();
    let mime = handle
        .codec_mime
        .read()
        .await
        .clone()
        .unwrap_or_else(|| "video/mp4; codecs=\"avc1.42e01e\"".to_string());

    let meta = json!({
        "type": "init",
        "mime": mime,
        "has_audio": st.has_audio,
        "video_codec": st.video_codec,
        "audio_codec": st.audio_codec,
        "width": st.width,
        "height": st.height,
    });
    if socket
        .send(Message::Text(meta.to_string().into()))
        .await
        .is_err()
    {
        return;
    }

    let mut rx = handle.live_tx.subscribe();

    if socket
        .send(Message::Binary(init_bytes.to_vec().into()))
        .await
        .is_err()
    {
        return;
    }

    // Send cached GOP so video renders immediately
    let gop: Vec<_> = handle.gop_buffer.read().await.iter().cloned().collect();
    for frag in gop {
        if socket
            .send(Message::Binary(frag.bytes.to_vec().into()))
            .await
            .is_err()
        {
            return;
        }
    }

    loop {
        tokio::select! {
            msg = rx.recv() => match msg {
                Ok(chunk) => {
                    if socket.send(Message::Binary(chunk.to_vec().into())).await.is_err() {
                        break;
                    }
                }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            }
        }
    }
}

struct ViewerGuard(std::sync::Arc<CameraHandle>);
impl Drop for ViewerGuard {
    fn drop(&mut self) {
        self.0.viewers.fetch_sub(1, Ordering::Relaxed);
    }
}

async fn live_h264_ws(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    ws: WebSocketUpgrade,
) -> Response {
    let Some(handle) = state.manager.get_handle(&id).await else {
        return api_error(StatusCode::NOT_FOUND, "Câmera não encontrada ou desligada.");
    };
    let ffmpeg_path = state.config.ffmpeg_path.clone();
    let encoder = state.h264_encoder.clone();
    ws.on_upgrade(move |socket| handle_live_h264_ws(socket, handle, ffmpeg_path, encoder))
}

async fn handle_live_h264_ws(
    mut socket: WebSocket,
    handle: std::sync::Arc<CameraHandle>,
    ffmpeg_path: String,
    encoder: String,
) {
    handle.viewers.fetch_add(1, Ordering::Relaxed);
    let _guard = ViewerGuard(handle.clone());

    let mut waited = 0u32;
    let init = loop {
        if let Some(b) = handle.init_segment.read().await.clone() {
            break Some(b);
        }
        if waited >= 32 {
            break None;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        waited += 1;
    };

    let Some(init_bytes) = init else {
        let _ = socket
            .send(Message::Text(
                json!({ "type": "error", "message": "Câmera sem stream pronto ainda." })
                    .to_string()
                    .into(),
            ))
            .await;
        return;
    };

    let gop: Vec<_> = handle.gop_buffer.read().await.iter().cloned().collect();
    let mut rx = handle.live_tx.subscribe();

    let mut cmd = Command::new(&ffmpeg_path);
    crate::config::hide_console_tokio(&mut cmd);
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-threads",
        "2",
        "-filter_threads",
        "1",
        "-filter_complex_threads",
        "1",
        "-fflags",
        "+nobuffer+genpts",
        "-flags",
        "low_delay",
        "-probesize",
        "524288",
        "-analyzeduration",
        "100000",
        "-i",
        "pipe:0",
        "-map",
        "0:v:0",
        "-map",
        "0:a:0?",
        "-vf",
        "scale='trunc(iw*min(1,min(1920/iw,1440/ih))/2)*2':'trunc(ih*min(1,min(1920/iw,1440/ih))/2)*2'",
    ]);
    apply_h264_encoder_args(&mut cmd, &encoder);
    cmd.args([
        "-c:a",
        "copy",
        "-f",
        "mp4",
        "-movflags",
        "frag_keyframe+empty_moov+default_base_moof",
        "-frag_duration",
        "100000",
        "-flush_packets",
        "1",
        "pipe:1",
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .kill_on_drop(true);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = socket
                .send(Message::Text(
                    json!({ "type": "error", "message": format!("Falha ao transcodificar H.264: {e}") })
                        .to_string()
                        .into(),
                ))
                .await;
            return;
        }
    };

    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();

    let feeder = tokio::spawn(async move {
        if stdin.write_all(&init_bytes).await.is_err() {
            return;
        }
        for frag in gop {
            if stdin.write_all(&frag.bytes).await.is_err() {
                return;
            }
        }
        loop {
            match rx.recv().await {
                Ok(chunk) => {
                    if stdin.write_all(&chunk).await.is_err() {
                        break;
                    }
                }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            }
        }
    });

    let mut demux = Fmp4Demuxer::new();
    let mut buf = vec![0u8; 64 * 1024];

    loop {
        tokio::select! {
            read_res = stdout.read(&mut buf) => match read_res {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    for ev in demux.push(&buf[..n]) {
                        match ev {
                            Mp4Event::Init { bytes, info } => {
                                let meta = json!({
                                    "type": "init",
                                    "mime": info.mime_type,
                                    "has_audio": info.has_audio,
                                    "video_codec": info.video_codec,
                                    "audio_codec": info.audio_codec,
                                    "width": info.width,
                                    "height": info.height,
                                    "transcoded": true,
                                    "encoder": encoder,
                                });
                                if socket.send(Message::Text(meta.to_string().into())).await.is_err() {
                                    break;
                                }
                                if socket.send(Message::Binary(bytes.to_vec().into())).await.is_err() {
                                    break;
                                }
                            }
                            Mp4Event::Fragment(frag) => {
                                if socket.send(Message::Binary(frag.bytes.to_vec().into())).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                }
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            }
        }
    }

    feeder.abort();
    let _ = child.kill().await;
    let _ = child.wait().await;
}

async fn live_mjpeg(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> Response {
    let Some(handle) = state.manager.get_handle(&id).await else {
        return api_error(StatusCode::NOT_FOUND, "Câmera não encontrada ou desligada.");
    };
    let Some(init_bytes) = handle.init_segment.read().await.clone() else {
        return api_error(StatusCode::SERVICE_UNAVAILABLE, "Stream ainda inicializando.");
    };

    let mut mjpeg_cmd = Command::new(&state.config.ffmpeg_path);
    crate::config::hide_console_tokio(&mut mjpeg_cmd);
    let mut child = match mjpeg_cmd
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-threads",
            "1",
            "-filter_threads",
            "1",
            "-i",
            "pipe:0",
            "-an",
            "-vf",
            "fps=12,scale='min(1280,iw)':-2",
            "-c:v",
            "mjpeg",
            "-q:v",
            "5",
            "-f",
            "mjpeg",
            "pipe:1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };

    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let gop: Vec<_> = handle.gop_buffer.read().await.iter().cloned().collect();
    let mut rx = handle.live_tx.subscribe();

    tokio::spawn(async move {
        let _keep_alive = child;
        if stdin.write_all(&init_bytes).await.is_err() {
            return;
        }
        for frag in gop {
            if stdin.write_all(&frag.bytes).await.is_err() {
                return;
            }
        }
        loop {
            match rx.recv().await {
                Ok(chunk) => {
                    if stdin.write_all(&chunk).await.is_err() {
                        break;
                    }
                }
                Err(RecvError::Lagged(_)) => continue,
                Err(RecvError::Closed) => break,
            }
        }
    });

    let body_stream = stream::unfold(
        (stdout, Vec::<u8>::with_capacity(128 * 1024), vec![0u8; 32 * 1024]),
        |(mut out, mut acc, mut buf)| async move {
            loop {
                if let Some(soi) = find_jpeg_marker(&acc, 0xFF, 0xD8, 0) {
                    if let Some(eoi) = find_jpeg_marker(&acc, 0xFF, 0xD9, soi + 2) {
                        let jpg = acc[soi..eoi + 2].to_vec();
                        acc.drain(..eoi + 2);
                        let mut part = Vec::with_capacity(jpg.len() + 96);
                        part.extend_from_slice(
                            format!(
                                "--frame\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n",
                                jpg.len()
                            )
                            .as_bytes(),
                        );
                        part.extend_from_slice(&jpg);
                        part.extend_from_slice(b"\r\n");
                        return Some((Ok::<_, std::io::Error>(part), (out, acc, buf)));
                    }
                }
                match out.read(&mut buf).await {
                    Ok(0) | Err(_) => return None,
                    Ok(n) => {
                        acc.extend_from_slice(&buf[..n]);
                        if acc.len() > 4 * 1024 * 1024 {
                            acc.clear();
                        }
                    }
                }
            }
        },
    );

    Response::builder()
        .status(StatusCode::OK)
        .header(
            header::CONTENT_TYPE,
            "multipart/x-mixed-replace; boundary=frame",
        )
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from_stream(body_stream))
        .unwrap()
}

fn find_jpeg_marker(data: &[u8], a: u8, b: u8, start: usize) -> Option<usize> {
    if data.len() < start + 2 {
        return None;
    }
    for i in start..data.len() - 1 {
        if data[i] == a && data[i + 1] == b {
            return Some(i);
        }
    }
    None
}

async fn camera_snapshot(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> Response {
    let Some(handle) = state.manager.get_handle(&id).await else {
        return api_error(StatusCode::NOT_FOUND, "Câmera não encontrada.");
    };
    let Some(jpg) = handle.snapshot.read().await.clone() else {
        return api_error(StatusCode::SERVICE_UNAVAILABLE, "Snapshot ainda não disponível.");
    };
    (
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        jpg,
    )
        .into_response()
}

async fn ptz_control(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<PtzRequest>,
) -> Response {
    let Ok(Some(cam)) = state.db.get_camera(&id) else {
        return api_error(StatusCode::NOT_FOUND, "Câmera não encontrada.");
    };
    match state.manager.execute_ptz(&cam, req).await {
        Ok(val) => Json(val).into_response(),
        Err(e) => api_error(StatusCode::BAD_REQUEST, e),
    }
}

async fn ptz_list_presets(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let Ok(Some(cam)) = state.db.get_camera(&id) else {
        return api_error(StatusCode::NOT_FOUND, "Câmera não encontrada.");
    };
    match state.manager.get_ptz_presets(&cam).await {
        Ok(presets) => Json(json!({ "presets": presets })).into_response(),
        Err(e) => api_error(StatusCode::BAD_REQUEST, e),
    }
}

async fn two_way_audio_talk(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    body: axum::body::Bytes,
) -> Response {
    let Ok(Some(cam)) = state.db.get_camera(&id) else {
        return api_error(StatusCode::NOT_FOUND, "Câmera não encontrada.");
    };
    if body.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "Nenhum áudio recebido.");
    }
    Json(json!({
        "ok": false,
        "camera": cam.name,
        "received_bytes": body.len(),
        "message": "Endpoint de áudio bidirecional recebido. Transmissão de volta (backchannel RTSP/ONVIF Profile T) depende de suporte explícito da câmera ao codec G.711/AAC de retorno."
    }))
    .into_response()
}

#[derive(Deserialize)]
struct ListQuery {
    camera_id: Option<String>,
    #[serde(default = "default_limit")]
    limit: usize,
}
fn default_limit() -> usize {
    120
}

async fn list_recordings(
    State(state): State<AppState>,
    Query(q): Query<ListQuery>,
) -> Response {
    let limit = q.limit.clamp(1, 500);
    match state
        .db
        .list_recordings(q.camera_id.as_deref(), limit)
    {
        Ok(list) => Json(list).into_response(),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct BulkDeleteBody {
    ids: Vec<String>,
}

async fn bulk_delete_recordings(
    State(state): State<AppState>,
    Json(body): Json<BulkDeleteBody>,
) -> Response {
    if body.ids.is_empty() {
        return Json(json!({ "ok": true, "deleted": 0, "events_deleted": 0 })).into_response();
    }
    match state.db.delete_recordings_bulk(&body.ids) {
        Ok(removed) => {
            let mut deleted = 0usize;
            let mut events_deleted = 0usize;
            for (rec, snaps) in removed {
                if is_path_inside_dir(Path::new(&rec.file_path), &state.config.recordings_dir) {
                    let _ = tokio::fs::remove_file(&rec.file_path).await;
                }
                events_deleted += snaps.len();
                remove_snapshot_files(&state.config.snapshots_dir, snaps).await;
                deleted += 1;
            }
            Json(json!({ "ok": true, "deleted": deleted, "events_deleted": events_deleted }))
                .into_response()
        }
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn delete_recording(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    match state.db.delete_recording(&id) {
        Ok(Some((rec, snaps))) => {
            if is_path_inside_dir(Path::new(&rec.file_path), &state.config.recordings_dir) {
                let _ = tokio::fs::remove_file(&rec.file_path).await;
            }
            let events_deleted = snaps.len();
            remove_snapshot_files(&state.config.snapshots_dir, snaps).await;
            Json(json!({ "ok": true, "events_deleted": events_deleted })).into_response()
        }
        Ok(None) => api_error(StatusCode::NOT_FOUND, "Gravação não encontrada."),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn stream_recording_file(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
) -> Response {
    let Ok(Some(rec)) = state.db.get_recording(&id) else {
        return api_error(StatusCode::NOT_FOUND, "Gravação não encontrada.");
    };
    let path = Path::new(&rec.file_path);
    if !is_path_inside_dir(path, &state.config.recordings_dir) {
        return api_error(StatusCode::FORBIDDEN, "Caminho de gravação inválido.");
    }
    let Ok(mut file) = tokio::fs::File::open(path).await else {
        return api_error(StatusCode::NOT_FOUND, "Arquivo MP4 não encontrado em disco.");
    };
    let Ok(meta) = file.metadata().await else {
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, "Falha ao ler metadados.");
    };
    let total_size = meta.len();

    let (start, end, partial) = if let Some(range_val) =
        headers.get(header::RANGE).and_then(|v| v.to_str().ok())
    {
        if let Some(spec) = range_val.strip_prefix("bytes=") {
            let mut parts = spec.splitn(2, '-');
            let s_str = parts.next().unwrap_or("");
            let e_str = parts.next().unwrap_or("");
            let s = s_str.parse::<u64>().unwrap_or(0);
            let e = e_str
                .parse::<u64>()
                .unwrap_or(total_size.saturating_sub(1))
                .min(total_size.saturating_sub(1));
            if s <= e && s < total_size {
                (s, e, true)
            } else {
                return StatusCode::RANGE_NOT_SATISFIABLE.into_response();
            }
        } else {
            (0, total_size.saturating_sub(1), false)
        }
    } else {
        (0, total_size.saturating_sub(1), false)
    };

    let content_len = end.saturating_sub(start) + if total_size == 0 { 0 } else { 1 };
    let _ = file.seek(SeekFrom::Start(start)).await;
    let body_stream = stream::unfold((file, content_len), |(mut f, remaining)| async move {
        if remaining == 0 {
            return None;
        }
        let to_read = remaining.min(64 * 1024) as usize;
        let mut buf = vec![0u8; to_read];
        match f.read(&mut buf).await {
            Ok(0) | Err(_) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok::<_, std::io::Error>(buf), (f, remaining - n as u64)))
            }
        }
    });

    let mut builder = Response::builder()
        .status(if partial {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        })
        .header(header::CONTENT_TYPE, "video/mp4")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, content_len.to_string());

    if let Ok(disp) = HeaderValue::from_str(&format!("inline; filename=\"{}\"", rec.filename)) {
        builder = builder.header(header::CONTENT_DISPOSITION, disp);
    }
    if partial {
        builder = builder.header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{end}/{total_size}"),
        );
    }
    builder.body(Body::from_stream(body_stream)).unwrap()
}

async fn list_events(State(state): State<AppState>, Query(q): Query<ListQuery>) -> Response {
    let limit = q.limit.clamp(1, 500);
    match state.db.list_events(q.camera_id.as_deref(), limit) {
        Ok(list) => Json(list).into_response(),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn delete_event_handler(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    match state.db.delete_event(&id) {
        Ok(Some(snap)) => {
            if !snap.is_empty() {
                remove_snapshot_files(&state.config.snapshots_dir, vec![snap]).await;
            }
            Json(json!({ "ok": true })).into_response()
        }
        Ok(None) => api_error(StatusCode::NOT_FOUND, "Evento não encontrado."),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn bulk_delete_events(
    State(state): State<AppState>,
    Json(body): Json<BulkDeleteBody>,
) -> Response {
    if body.ids.is_empty() {
        return Json(json!({ "ok": true, "deleted": 0 })).into_response();
    }
    match state.db.delete_events_bulk(&body.ids) {
        Ok((deleted, snaps)) => {
            remove_snapshot_files(&state.config.snapshots_dir, snaps).await;
            Json(json!({ "ok": true, "deleted": deleted })).into_response()
        }
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

#[derive(Deserialize)]
struct ClearEventsBody {
    camera_id: Option<String>,
}

async fn clear_events_handler(
    State(state): State<AppState>,
    Json(body): Json<ClearEventsBody>,
) -> Response {
    let cid = body
        .camera_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match state.db.clear_events(cid) {
        Ok((deleted, snaps)) => {
            remove_snapshot_files(&state.config.snapshots_dir, snaps).await;
            Json(json!({ "ok": true, "deleted": deleted })).into_response()
        }
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}

async fn remove_snapshot_files(snapshots_dir: &Path, files: Vec<String>) {
    for snap in files {
        let safe = Path::new(&snap)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        if !safe.is_empty() && safe.ends_with(".jpg") {
            let _ = tokio::fs::remove_file(snapshots_dir.join(safe)).await;
        }
    }
}

async fn event_snapshot(
    State(state): State<AppState>,
    AxumPath(filename): AxumPath<String>,
) -> Response {
    if filename.contains('/')
        || filename.contains('\\')
        || filename.contains("..")
        || !filename.ends_with(".jpg")
    {
        return api_error(StatusCode::BAD_REQUEST, "Nome de snapshot inválido.");
    }
    let path = state.config.snapshots_dir.join(&filename);
    match tokio::fs::read(&path).await {
        Ok(bytes) => ([(header::CONTENT_TYPE, "image/jpeg")], bytes).into_response(),
        Err(_) => api_error(StatusCode::NOT_FOUND, "Snapshot não encontrado."),
    }
}

fn is_path_inside_dir(target: &Path, base: &Path) -> bool {
    let Ok(base_c) = std::fs::canonicalize(base) else {
        return false;
    };
    let Ok(target_c) = std::fs::canonicalize(target) else {
        return false;
    };
    target_c.starts_with(base_c)
}
