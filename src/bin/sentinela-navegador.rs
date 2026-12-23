#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::net::{SocketAddr, TcpStream};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn main() {
    let port: u16 = std::env::var("VMS_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(19554);

    let url = format!("http://127.0.0.1:{port}");
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();

    // If Sentinela (desktop app or server) is already running on this port, just open the browser.
    if is_port_open(&addr) {
        open_browser(&url);
        return;
    }

    let exe_dir = match std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
    {
        Some(d) => d,
        None => return,
    };

    let main_exe = exe_dir.join("sentinela.exe");
    if !main_exe.is_file() {
        show_error(
            "Sentinela — Navegador",
            "Não encontrei o arquivo sentinela.exe na mesma pasta.\n\nMantenha os dois executáveis juntos na mesma pasta.",
        );
        return;
    }

    let mut cmd = Command::new(&main_exe);
    cmd.current_dir(&exe_dir)
        .args(["--server", "--host", "127.0.0.1", "--port", &port.to_string()]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    if let Err(e) = cmd.spawn() {
        show_error(
            "Sentinela — Navegador",
            &format!("Erro ao iniciar o Sentinela:\n{e}"),
        );
        return;
    }

    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(8) {
        if is_port_open(&addr) {
            break;
        }
        thread::sleep(Duration::from_millis(120));
    }

    open_browser(&url);
}

fn is_port_open(addr: &SocketAddr) -> bool {
    TcpStream::connect_timeout(addr, Duration::from_millis(250)).is_ok()
}

fn open_browser(url: &str) {
    let mut cmd = Command::new("cmd");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = cmd.args(["/C", "start", "", url]).spawn();
}

#[cfg(windows)]
fn show_error(title: &str, message: &str) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(hwnd: *mut core::ffi::c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
    }
    let to_wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let t = to_wide(title);
    let m = to_wide(message);
    unsafe {
        MessageBoxW(core::ptr::null_mut(), m.as_ptr(), t.as_ptr(), 0x10);
    }
}

#[cfg(not(windows))]
fn show_error(title: &str, message: &str) {
    eprintln!("{title}: {message}");
}
