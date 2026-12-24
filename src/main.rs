#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

// =========================================================================
//  ____  _____ _   _ _____ ___ _   _ _____ _        _
// / ___|| ____| \ | |_   _|_ _| \ | | ____| |      / \
// \___ \|  _| |  \| | | |  | ||  \| |  _| | |     / _ \
//  ___) | |___| |\  | | |  | || |\  | |___| |___ / ___ \
// |____/|_____|_| \_| |_| |___|_| \_|_____|_____/_/   \_\
//
//  Easter egg: FERNANDO VOCÊ NÃO VAI ACHAR NADA DE ERRADO
// =========================================================================

mod ai;
mod api;
mod config;
mod db;
mod drivers;
mod engine;
mod models;
mod motion;
mod mp4;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;

use tokio::sync::oneshot;
use tracing::info;
use tracing_subscriber::EnvFilter;

use crate::config::AppConfig;
use crate::db::Database;
use crate::engine::{AppState, CameraManager, run_retention_loop};

fn init_logging(cfg: &AppConfig) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    if !cfg.server_mode && cfg!(all(windows, not(debug_assertions))) {
        let log_path = cfg.data_dir.join("vms.log");
        if let Ok(meta) = std::fs::metadata(&log_path) {
            if meta.len() > 2 * 1024 * 1024 {
                let _ = std::fs::write(&log_path, b"");
            }
        }
        if let Ok(file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
        {
            let _ = tracing_subscriber::fmt()
                .with_env_filter(filter)
                .with_ansi(false)
                .with_writer(std::sync::Mutex::new(file))
                .try_init();
            return;
        }
    }
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

async fn run_backend(
    cfg: AppConfig,
    ready_tx: Option<oneshot::Sender<SocketAddr>>,
    shutdown_rx: Option<oneshot::Receiver<()>>,
    allow_ephemeral_fallback: bool,
) -> Result<(), String> {
    let db = Database::open(&cfg.db_path)
        .map_err(|e| format!("Erro abrindo banco SQLite {:?}: {e}", cfg.db_path))?;
    let _ = db.mark_stale_recordings_interrupted();
    if let Ok(orphan_snaps) = db.prune_orphaned_events() {
        for snap in orphan_snaps {
            let safe = std::path::Path::new(&snap)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            if !safe.is_empty() && safe.ends_with(".jpg") {
                let _ = std::fs::remove_file(cfg.snapshots_dir.join(safe));
            }
        }
    }

    let (ffmpeg_available, ffmpeg_version) = AppState::check_ffmpeg(&cfg.ffmpeg_path);
    let h264_encoder = if ffmpeg_available {
        AppState::detect_best_h264_encoder(&cfg.ffmpeg_path)
    } else {
        "libx264".to_string()
    };
    let hevc_encoder = if ffmpeg_available {
        AppState::detect_best_hevc_encoder(&cfg.ffmpeg_path)
    } else {
        "libx265".to_string()
    };
    let has_av1 = ffmpeg_available && AppState::encoder_works(&cfg.ffmpeg_path, "libsvtav1");
    info!(
        ffmpeg_available,
        ffmpeg_path = %cfg.ffmpeg_path,
        h264_encoder = %h264_encoder,
        hevc_encoder = %hevc_encoder,
        has_av1,
        ffmpeg_version = %ffmpeg_version,
        "FFmpeg check"
    );

    let ai = ai::AiDetector::discover();
    let ai_available = ai.is_available();
    info!(ai_available, "AI detector check");

    let mut sys = sysinfo::System::new();
    sys.refresh_cpu_usage();
    sys.refresh_memory();
    let compress_sem = Arc::new(tokio::sync::Semaphore::new(1));
    let manager = Arc::new(CameraManager::new(
        cfg.clone(),
        db.clone(),
        hevc_encoder.clone(),
        has_av1,
        compress_sem.clone(),
        ai.clone(),
    ));
    let state = AppState {
        config: cfg.clone(),
        db,
        manager: manager.clone(),
        sys: Arc::new(tokio::sync::Mutex::new(sys)),
        ffmpeg_available,
        ffmpeg_version,
        h264_encoder,
        hevc_encoder,
        has_av1,
        ai_available,
        compress_sem,
        started_at: Instant::now(),
    };

    manager.start_all_from_db().await;
    tokio::spawn(run_retention_loop(state.clone()));

    let app = api::router(state);
    let desired: SocketAddr = format!("{}:{}", cfg.bind_host, cfg.bind_port)
        .parse()
        .unwrap_or_else(|_| SocketAddr::from(([127, 0, 0, 1], cfg.bind_port)));

    let listener = match tokio::net::TcpListener::bind(desired).await {
        Ok(l) => l,
        Err(e) if allow_ephemeral_fallback => {
            info!(
                error = %e,
                "Porta {desired} ocupada; usando porta livre automaticamente."
            );
            tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .map_err(|err| format!("Não foi possível abrir porta local: {err}"))?
        }
        Err(e) => return Err(format!("Não foi possível abrir {desired}: {e}")),
    };

    let bound_addr = listener
        .local_addr()
        .map_err(|e| format!("Falha lendo endereço local: {e}"))?;
    info!("Sentinela rodando em http://{bound_addr}");
    if cfg.api_token.is_some() {
        info!("Autenticação por VMS_TOKEN ativada.");
    }

    if let Some(tx) = ready_tx {
        let _ = tx.send(bound_addr);
    }

    let shutdown = async move {
        if let Some(rx) = shutdown_rx {
            tokio::select! {
                _ = rx => {}
                _ = tokio::signal::ctrl_c() => {}
            }
        } else {
            let _ = tokio::signal::ctrl_c().await;
        }
        info!("Encerrando Sentinela e finalizando gravações ativas...");
    };

    let _ = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await;

    manager.stop_all().await;
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    info!("Encerrado.");
    Ok(())
}

fn main() {
    let cfg = AppConfig::from_env_and_args();
    if let Err(e) = cfg.ensure_dirs() {
        eprintln!("Erro criando diretórios de dados: {e}");
        std::process::exit(1);
    }
    init_logging(&cfg);

    #[cfg(windows)]
    if !cfg.server_mode {
        run_desktop_window(cfg);
        return;
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Falha iniciando runtime Tokio");
    if let Err(e) = rt.block_on(run_backend(cfg, None, None, false)) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn run_desktop_window(cfg: AppConfig) {
    use tao::dpi::LogicalSize;
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoop};
    use tao::window::{Theme, WindowBuilder};
    use wry::{WebViewBuilder, WebViewBuilderExtWindows};

    let (ready_tx, ready_rx) = oneshot::channel::<SocketAddr>();
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let cfg_bg = cfg.clone();

    let server_thread = std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("Falha iniciando runtime Tokio");
        if let Err(e) = rt.block_on(run_backend(cfg_bg, Some(ready_tx), Some(shutdown_rx), true)) {
            tracing::error!(error = %e, "Erro fatal no backend");
        }
    });

    let Ok(addr) = ready_rx.blocking_recv() else {
        return;
    };
    let url = format!("http://{addr}/");

    let event_loop = EventLoop::new();
    let window = match WindowBuilder::new()
        .with_title("Sentinela — Central de Monitoramento")
        .with_window_icon(load_window_icon())
        .with_inner_size(LogicalSize::new(1360.0, 820.0))
        .with_min_inner_size(LogicalSize::new(900.0, 600.0))
        .with_theme(Some(Theme::Dark))
        .build(&event_loop)
    {
        Ok(w) => w,
        Err(e) => {
            tracing::error!(error = %e, "Falha abrindo janela nativa; abrindo navegador padrao.");
            open_default_browser(&url);
            let _ = server_thread.join();
            return;
        }
    };

    let webview_res = WebViewBuilder::new()
        .with_url(&url)
        .with_autoplay(true)
        .with_background_color((7, 8, 10, 255))
        .with_additional_browser_args(concat!(
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Translate,OptimizationHints,MediaRouter ",
            "--autoplay-policy=no-user-gesture-required ",
            "--renderer-process-limit=1 ",
            "--disable-background-networking ",
            "--disable-component-update ",
            "--disable-extensions ",
            "--disable-sync ",
            "--disable-default-apps ",
            "--disable-gpu-shader-disk-cache ",
            "--disk-cache-size=16777216 ",
            "--media-cache-size=8388608 ",
            "--js-flags=--max-old-space-size=96"
        ))
        .with_initialization_script("window.__VMS_DESKTOP__ = true;")
        .with_new_window_req_handler(|target_url, _| {
            if target_url.starts_with("http://") || target_url.starts_with("https://") {
                open_default_browser(&target_url);
            }
            wry::NewWindowResponse::Deny
        })
        .build(&window);

    let _webview = match webview_res {
        Ok(wv) => wv,
        Err(e) => {
            tracing::error!(
                error = %e,
                "WebView2 indisponível; abrindo no navegador padrão."
            );
            drop(window);
            open_default_browser(&url);
            let _ = server_thread.join();
            return;
        }
    };

    let mut shutdown_tx = Some(shutdown_tx);
    let mut server_thread = Some(server_thread);

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        if let Event::WindowEvent {
            event: WindowEvent::CloseRequested,
            ..
        } = event
        {
            if let Some(tx) = shutdown_tx.take() {
                let _ = tx.send(());
            }
            if let Some(handle) = server_thread.take() {
                let _ = handle.join();
            }
            *control_flow = ControlFlow::Exit;
        }
    });
}

#[cfg(windows)]
fn load_window_icon() -> Option<tao::window::Icon> {
    let bytes = include_bytes!("../assets/icon-64.png");
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    tao::window::Icon::from_rgba(img.into_raw(), w, h).ok()
}

#[cfg(windows)]
fn open_default_browser(url: &str) {
    let mut cmd = std::process::Command::new("cmd");
    crate::config::hide_console_std(&mut cmd);
    let _ = cmd.args(["/C", "start", "", url]).spawn();
}
