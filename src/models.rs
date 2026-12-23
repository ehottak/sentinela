use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CameraProtocol {
    Rtsp,
    Onvif,
    Dvrip,
    P2pBridge,
    TestPattern,
}

impl CameraProtocol {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Rtsp => "rtsp",
            Self::Onvif => "onvif",
            Self::Dvrip => "dvrip",
            Self::P2pBridge => "p2p_bridge",
            Self::TestPattern => "test_pattern",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "onvif" => Self::Onvif,
            "dvrip" => Self::Dvrip,
            "p2p_bridge" => Self::P2pBridge,
            "test_pattern" => Self::TestPattern,
            _ => Self::Rtsp,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RecordingMode {
    Off,
    Continuous,
    Motion,
}

impl RecordingMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Continuous => "continuous",
            Self::Motion => "motion",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "continuous" => Self::Continuous,
            "motion" => Self::Motion,
            _ => Self::Off,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RtspTransport {
    Tcp,
    Udp,
}

impl RtspTransport {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Udp => "udp",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "udp" => Self::Udp,
            _ => Self::Tcp,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MotionZone {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl MotionZone {
    pub fn clamped(&self) -> Self {
        let x = self.x.clamp(0.0, 0.99);
        let y = self.y.clamp(0.0, 0.99);
        let w = self.w.clamp(0.01, 1.0 - x);
        let h = self.h.clamp(0.01, 1.0 - y);
        Self { x, y, w, h }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MotionConfig {
    pub enabled: bool,
    pub sensitivity: u8,
    pub min_area_percent: f32,
    #[serde(default = "default_max_area")]
    pub max_area_percent: f32,
    #[serde(default = "default_min_frames")]
    pub min_consecutive_frames: u8,
    pub cooldown_secs: u64,
    pub pre_buffer_secs: u64,
    pub post_record_secs: u64,
    pub zone: Option<MotionZone>,
    #[serde(default)]
    pub exclude_zones: Vec<MotionZone>,
    #[serde(default)]
    pub schedule_enabled: bool,
    #[serde(default = "default_sched_start")]
    pub schedule_start: String,
    #[serde(default = "default_sched_end")]
    pub schedule_end: String,
    #[serde(default)]
    pub ai_enabled: bool,
    #[serde(default = "default_ai_classes")]
    pub ai_classes: Vec<String>,
    #[serde(default = "default_ai_conf")]
    pub ai_confidence: f32,
}

fn default_max_area() -> f32 {
    65.0
}
fn default_min_frames() -> u8 {
    2
}
fn default_sched_start() -> String {
    "00:00".to_string()
}
fn default_sched_end() -> String {
    "23:59".to_string()
}
fn default_ai_classes() -> Vec<String> {
    vec!["person".to_string()]
}
fn default_ai_conf() -> f32 {
    0.40
}

impl Default for MotionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            sensitivity: 50,
            min_area_percent: 4.0,
            max_area_percent: default_max_area(),
            min_consecutive_frames: default_min_frames(),
            cooldown_secs: 15,
            pre_buffer_secs: 6,
            post_record_secs: 12,
            zone: None,
            exclude_zones: Vec::new(),
            schedule_enabled: false,
            schedule_start: default_sched_start(),
            schedule_end: default_sched_end(),
            ai_enabled: false,
            ai_classes: default_ai_classes(),
            ai_confidence: default_ai_conf(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Camera {
    pub id: String,
    pub name: String,
    pub protocol: CameraProtocol,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    pub channel: u16,
    pub rtsp_url: String,
    pub substream_url: String,
    pub onvif_xaddr: String,
    pub onvif_profile_token: String,
    pub p2p_cloud_id: String,
    pub rtsp_transport: RtspTransport,
    pub audio_enabled: bool,
    pub record_mode: RecordingMode,
    pub segment_secs: u64,
    pub ptz_enabled: bool,
    pub motion: MotionConfig,
    pub enabled: bool,
    pub sort_order: i32,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraView {
    pub id: String,
    pub name: String,
    pub protocol: CameraProtocol,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub has_password: bool,
    pub channel: u16,
    pub rtsp_url_masked: String,
    pub substream_url_masked: String,
    pub onvif_xaddr: String,
    pub onvif_profile_token: String,
    pub p2p_cloud_id: String,
    pub rtsp_transport: RtspTransport,
    pub audio_enabled: bool,
    pub record_mode: RecordingMode,
    pub segment_secs: u64,
    pub ptz_enabled: bool,
    pub motion: MotionConfig,
    pub enabled: bool,
    pub sort_order: i32,
    pub created_at: String,
    pub status: CameraRuntimeStatus,
}

impl Camera {
    pub fn to_view(&self, status: CameraRuntimeStatus) -> CameraView {
        CameraView {
            id: self.id.clone(),
            name: self.name.clone(),
            protocol: self.protocol,
            host: self.host.clone(),
            port: self.port,
            username: self.username.clone(),
            has_password: !self.password.is_empty(),
            channel: self.channel,
            rtsp_url_masked: mask_url_credentials(&self.rtsp_url),
            substream_url_masked: mask_url_credentials(&self.substream_url),
            onvif_xaddr: self.onvif_xaddr.clone(),
            onvif_profile_token: self.onvif_profile_token.clone(),
            p2p_cloud_id: self.p2p_cloud_id.clone(),
            rtsp_transport: self.rtsp_transport,
            audio_enabled: self.audio_enabled,
            record_mode: self.record_mode,
            segment_secs: self.segment_secs,
            ptz_enabled: self.ptz_enabled,
            motion: self.motion.clone(),
            enabled: self.enabled,
            sort_order: self.sort_order,
            created_at: self.created_at.clone(),
            status,
        }
    }
}

pub fn mask_url_credentials(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Ok(mut parsed) = Url::parse(trimmed) {
        if parsed.password().is_some() {
            let _ = parsed.set_password(Some("****"));
        }
        let mut s = parsed.to_string();
        // Mask XMeye-style query password parameters (&password=xxx)
        if let Some(idx) = s.to_ascii_lowercase().find("password=") {
            let start = idx + "password=".len();
            let rest = &s[start..];
            let end = rest.find('&').map(|p| start + p).unwrap_or(s.len());
            s.replace_range(start..end, "****");
        }
        return s;
    }
    trimmed.to_string()
}

pub fn inject_credentials_into_url(raw: &str, username: &str, password: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || username.is_empty() {
        return trimmed.to_string();
    }
    if let Ok(mut parsed) = Url::parse(trimmed) {
        if parsed.username().is_empty() && parsed.password().is_none() {
            let _ = parsed.set_username(username);
            if !password.is_empty() {
                let _ = parsed.set_password(Some(password));
            }
            return parsed.to_string();
        }
    }
    trimmed.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraInput {
    pub name: String,
    pub protocol: CameraProtocol,
    #[serde(default)]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default = "default_channel")]
    pub channel: u16,
    #[serde(default)]
    pub rtsp_url: String,
    #[serde(default)]
    pub substream_url: String,
    #[serde(default)]
    pub onvif_xaddr: String,
    #[serde(default)]
    pub onvif_profile_token: String,
    #[serde(default)]
    pub p2p_cloud_id: String,
    #[serde(default = "default_transport")]
    pub rtsp_transport: RtspTransport,
    #[serde(default = "default_true")]
    pub audio_enabled: bool,
    #[serde(default = "default_record_mode")]
    pub record_mode: RecordingMode,
    #[serde(default = "default_segment_secs")]
    pub segment_secs: u64,
    #[serde(default)]
    pub ptz_enabled: bool,
    #[serde(default)]
    pub motion: MotionConfig,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub sort_order: i32,
}

fn default_port() -> u16 {
    554
}
fn default_channel() -> u16 {
    1
}
fn default_transport() -> RtspTransport {
    RtspTransport::Tcp
}
fn default_true() -> bool {
    true
}
fn default_record_mode() -> RecordingMode {
    RecordingMode::Motion
}
fn default_segment_secs() -> u64 {
    60
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StreamState {
    Offline,
    Connecting,
    Online,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VirtualPtzState {
    pub pan: f32,
    pub tilt: f32,
    pub zoom: f32,
}

impl Default for VirtualPtzState {
    fn default() -> Self {
        Self {
            pan: 0.0,
            tilt: 0.0,
            zoom: 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraRuntimeStatus {
    pub state: StreamState,
    pub last_error: Option<String>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub has_audio: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bitrate_kbps: u64,
    pub recording: bool,
    pub active_recording_id: Option<String>,
    pub motion_active: bool,
    pub last_motion_at: Option<String>,
    pub last_motion_score: f32,
    pub reconnect_count: u64,
    pub started_at: Option<String>,
    pub uptime_secs: u64,
    pub viewers: usize,
    pub ptz_supported: bool,
    pub ptz_mode: String,
    pub virtual_ptz: VirtualPtzState,
    pub has_snapshot: bool,
    pub active_stream_url_masked: String,
}

impl Default for CameraRuntimeStatus {
    fn default() -> Self {
        Self {
            state: StreamState::Offline,
            last_error: None,
            video_codec: None,
            audio_codec: None,
            has_audio: false,
            width: None,
            height: None,
            bitrate_kbps: 0,
            recording: false,
            active_recording_id: None,
            motion_active: false,
            last_motion_at: None,
            last_motion_score: 0.0,
            reconnect_count: 0,
            started_at: None,
            uptime_secs: 0,
            viewers: 0,
            ptz_supported: false,
            ptz_mode: "none".to_string(),
            virtual_ptz: VirtualPtzState::default(),
            has_snapshot: false,
            active_stream_url_masked: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordingEntry {
    pub id: String,
    pub camera_id: String,
    pub camera_name: String,
    pub file_path: String,
    pub filename: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub duration_secs: f64,
    pub size_bytes: u64,
    pub trigger: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MotionEvent {
    pub id: String,
    pub camera_id: String,
    pub camera_name: String,
    pub detected_at: String,
    pub score: f32,
    pub area_percent: f32,
    pub snapshot_file: Option<String>,
    pub recording_id: Option<String>,
    #[serde(default)]
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PtzPreset {
    pub token: String,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PtzRequest {
    Move {
        #[serde(default)]
        pan: f32,
        #[serde(default)]
        tilt: f32,
        #[serde(default)]
        zoom: f32,
        #[serde(default = "default_ptz_ms")]
        duration_ms: u64,
    },
    Stop,
    GotoPreset {
        token: String,
    },
    SetPreset {
        name: String,
    },
    RemovePreset {
        token: String,
    },
    Home,
}

fn default_ptz_ms() -> u64 {
    600
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredDevice {
    pub ip: String,
    pub ports: Vec<u16>,
    pub protocols: Vec<String>,
    pub onvif_xaddrs: Vec<String>,
    pub manufacturer: Option<String>,
    pub model: Option<String>,
    pub name: Option<String>,
    pub suggested_rtsp_urls: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub max_storage_gb: f64,
    pub retention_days: u32,
    pub default_segment_secs: u64,
    pub motion_check_fps: f32,
    pub ffmpeg_hwaccel: String,
    #[serde(default = "default_recording_compression")]
    pub recording_compression: String,
}

fn default_recording_compression() -> String {
    "max_av1".to_string()
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            max_storage_gb: 20.0,
            retention_days: 7,
            default_segment_secs: 60,
            motion_check_fps: 2.0,
            ffmpeg_hwaccel: "none".to_string(),
            recording_compression: default_recording_compression(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemStats {
    pub cpu_percent: f32,
    pub memory_used_mb: u64,
    pub memory_total_mb: u64,
    pub process_memory_mb: u64,
    pub disk_used_gb: f64,
    pub disk_total_gb: f64,
    pub recordings_bytes: u64,
    pub recordings_count: usize,
    pub events_count: usize,
    pub cameras_total: usize,
    pub cameras_online: usize,
    pub cameras_recording: usize,
    pub ffmpeg_available: bool,
    pub ffmpeg_version: String,
    pub live_h264_encoder: String,
    pub ai_available: bool,
    pub app_uptime_secs: u64,
}
