use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub recordings_dir: PathBuf,
    pub snapshots_dir: PathBuf,
    pub bind_host: String,
    pub bind_port: u16,
    pub ffmpeg_path: String,
    pub api_token: Option<String>,
    pub server_mode: bool,
}

impl AppConfig {
    pub fn from_env_and_args() -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()));

        let default_data_dir = match exe_dir {
            Some(ref d) if d.join("ffmpeg.exe").exists() || d.join("data").exists() => {
                d.join("data")
            }
            _ => PathBuf::from("data"),
        };

        let mut data_dir = std::env::var("VMS_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or(default_data_dir);
        let mut bind_host = std::env::var("VMS_HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
        let mut bind_port: u16 = std::env::var("VMS_PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(19554);

        let ffmpeg_path = std::env::var("VMS_FFMPEG")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| resolve_bundled_ffmpeg(exe_dir.as_deref()));

        let api_token = std::env::var("VMS_TOKEN")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let mut server_mode = std::env::var("VMS_SERVER")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);

        let args: Vec<String> = std::env::args().collect();
        let mut i = 1;
        while i < args.len() {
            match args[i].as_str() {
                "--server" | "--headless" => {
                    server_mode = true;
                }
                "--host" => {
                    if let Some(v) = args.get(i + 1) {
                        bind_host = v.clone();
                        i += 1;
                    }
                }
                "--port" => {
                    if let Some(v) = args.get(i + 1).and_then(|s| s.parse().ok()) {
                        bind_port = v;
                        i += 1;
                    }
                }
                "--data-dir" => {
                    if let Some(v) = args.get(i + 1) {
                        data_dir = PathBuf::from(v);
                        i += 1;
                    }
                }
                _ => {}
            }
            i += 1;
        }

        let db_path = data_dir.join("vms.db");
        let recordings_dir = data_dir.join("recordings");
        let snapshots_dir = data_dir.join("snapshots");

        Self {
            data_dir,
            db_path,
            recordings_dir,
            snapshots_dir,
            bind_host,
            bind_port,
            ffmpeg_path,
            api_token,
            server_mode,
        }
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(&self.recordings_dir)?;
        std::fs::create_dir_all(&self.snapshots_dir)?;
        Ok(())
    }
}

fn resolve_bundled_ffmpeg(exe_dir: Option<&std::path::Path>) -> String {
    if let Some(dir) = exe_dir {
        for candidate in [
            dir.join("ffmpeg.exe"),
            dir.join("bin").join("ffmpeg.exe"),
            dir.join("ffmpeg"),
        ] {
            if candidate.is_file() {
                return candidate.to_string_lossy().to_string();
            }
        }
    }
    "ffmpeg".to_string()
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn hide_console_tokio(cmd: &mut tokio::process::Command) -> &mut tokio::process::Command {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

pub fn hide_console_std(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}
