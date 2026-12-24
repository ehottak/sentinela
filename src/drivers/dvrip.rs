use std::time::Duration;

use md5::{Digest, Md5};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::models::Camera;

pub const DVRIP_HEAD_MAGIC: u8 = 0xFF;
pub const MSG_LOGIN_REQ: u16 = 1000;
pub const MSG_SYSTEM_INFO_REQ: u16 = 1020;
pub const MSG_CONFIG_GET_REQ: u16 = 1042;
pub const MSG_PTZ_REQ: u16 = 1400;

/// Computes the classic XiongMai / XMeye / Sofia 8-char compressed MD5 password hash.
pub fn sofia_hash(password: &str) -> String {
    const TABLE: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let digest = Md5::digest(password.as_bytes());
    let mut out = String::with_capacity(8);
    for i in 0..8 {
        let sum = (digest[2 * i] as u16 + digest[2 * i + 1] as u16) as usize;
        out.push(TABLE[sum % TABLE.len()] as char);
    }
    out
}

/// Encodes a DVRIP / Sofia binary packet header (20 bytes) + JSON payload + NUL terminator.
pub fn encode_packet(session_id: u32, seq: u32, msg_id: u16, payload: &Value) -> Vec<u8> {
    let mut body = serde_json::to_vec(payload).unwrap_or_default();
    body.push(0x0A);
    body.push(0x00);

    let mut pkt = Vec::with_capacity(20 + body.len());
    pkt.push(DVRIP_HEAD_MAGIC);
    pkt.push(0x00); // version
    pkt.push(0x00); // reserved
    pkt.push(0x00); // reserved
    pkt.extend_from_slice(&session_id.to_le_bytes());
    pkt.extend_from_slice(&seq.to_le_bytes());
    pkt.push(0x00); // total packet
    pkt.push(0x00); // current packet
    pkt.extend_from_slice(&msg_id.to_le_bytes());
    pkt.extend_from_slice(&(body.len() as u32).to_le_bytes());
    pkt.extend_from_slice(&body);
    pkt
}

#[derive(Debug, Clone)]
pub struct DvripPacket {
    pub session_id: u32,
    pub json: Value,
}

async fn recv_packet(stream: &mut TcpStream) -> Result<DvripPacket, String> {
    let mut hdr = [0u8; 20];
    timeout(Duration::from_secs(4), stream.read_exact(&mut hdr))
        .await
        .map_err(|_| "Timeout aguardando resposta DVRIP.".to_string())?
        .map_err(|e| format!("Erro lendo cabeçalho DVRIP: {e}"))?;

    if hdr[0] != DVRIP_HEAD_MAGIC {
        return Err(format!(
            "Cabeçalho DVRIP inválido (esperado 0xFF, recebido 0x{:02X}).",
            hdr[0]
        ));
    }
    let session_id = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
    let msg_id = u16::from_le_bytes([hdr[14], hdr[15]]);
    let _ = msg_id;
    let data_len = u32::from_le_bytes([hdr[16], hdr[17], hdr[18], hdr[19]]) as usize;
    if data_len > 2 * 1024 * 1024 {
        return Err("Payload DVRIP excedeu limite seguro de 2MB.".to_string());
    }

    let mut body = vec![0u8; data_len];
    timeout(Duration::from_secs(4), stream.read_exact(&mut body))
        .await
        .map_err(|_| "Timeout lendo payload DVRIP.".to_string())?
        .map_err(|e| format!("Erro lendo payload DVRIP: {e}"))?;

    let trimmed = body
        .iter()
        .copied()
        .take_while(|b| *b != 0)
        .collect::<Vec<_>>();
    let json: Value = serde_json::from_slice(&trimmed)
        .map_err(|e| format!("Resposta JSON DVRIP inválida: {e}"))?;

    Ok(DvripPacket {
        session_id,
        json,
    })
}

async fn login_session(
    host: &str,
    port: u16,
    username: &str,
    password: &str,
) -> Result<(TcpStream, u32), String> {
    let addr = format!("{host}:{port}");
    let mut stream = timeout(Duration::from_secs(4), TcpStream::connect(&addr))
        .await
        .map_err(|_| format!("Timeout conectando DVRIP em {addr}."))?
        .map_err(|e| format!("Erro conectando DVRIP em {addr}: {e}"))?;

    let payload = json!({
        "EncryptType": "MD5",
        "LoginType": "DVRIP-Web",
        "PassWord": sofia_hash(password),
        "UserName": if username.is_empty() { "admin" } else { username },
    });

    let pkt = encode_packet(0, 0, MSG_LOGIN_REQ, &payload);
    stream
        .write_all(&pkt)
        .await
        .map_err(|e| format!("Erro enviando login DVRIP: {e}"))?;

    let resp = recv_packet(&mut stream).await?;
    let ret = resp.json.get("Ret").and_then(|v| v.as_i64()).unwrap_or(-1);
    if ret != 100 && ret != 515 {
        return Err(format!("Login DVRIP recusado (Ret={ret}). Verifique usuário/senha."));
    }
    let session_hex = resp
        .json
        .get("SessionID")
        .and_then(|v| v.as_str())
        .unwrap_or("0x0");
    let parsed_sid = u32::from_str_radix(session_hex.trim_start_matches("0x"), 16)
        .unwrap_or(resp.session_id);

    Ok((stream, parsed_sid))
}

pub async fn probe_rtsp_port(
    host: &str,
    dvrip_port: u16,
    username: &str,
    password: &str,
) -> Result<u16, String> {
    let (mut stream, session_id) = login_session(host, dvrip_port, username, password).await?;
    let req = json!({
        "Name": "NetWork.NetCommon",
        "SessionID": format!("0x{session_id:08X}"),
    });
    let pkt = encode_packet(session_id, 1, MSG_CONFIG_GET_REQ, &req);
    stream
        .write_all(&pkt)
        .await
        .map_err(|e| format!("Erro consultando NetWork.NetCommon: {e}"))?;

    if let Ok(resp) = recv_packet(&mut stream).await {
        if let Some(p) = resp
            .json
            .get("NetWork.NetCommon")
            .and_then(|n| n.get("RTSPPort"))
            .and_then(|v| v.as_u64())
        {
            if p > 0 && p <= 65535 {
                return Ok(p as u16);
            }
        }
    }

    let req2 = json!({
        "Name": "NetWork.RTSP",
        "SessionID": format!("0x{session_id:08X}"),
    });
    let pkt2 = encode_packet(session_id, 2, MSG_CONFIG_GET_REQ, &req2);
    let _ = stream.write_all(&pkt2).await;
    if let Ok(resp) = recv_packet(&mut stream).await {
        if let Some(p) = resp
            .json
            .get("NetWork.RTSP")
            .and_then(|n| n.get("Port"))
            .and_then(|v| v.as_u64())
        {
            if p > 0 && p <= 65535 {
                return Ok(p as u16);
            }
        }
    }

    Ok(554)
}

pub async fn probe_device_info(
    host: &str,
    dvrip_port: u16,
    username: &str,
    password: &str,
) -> Result<Value, String> {
    let (mut stream, session_id) = login_session(host, dvrip_port, username, password).await?;
    let req = json!({
        "Name": "SystemInfo",
        "SessionID": format!("0x{session_id:08X}"),
    });
    let pkt = encode_packet(session_id, 1, MSG_SYSTEM_INFO_REQ, &req);
    stream
        .write_all(&pkt)
        .await
        .map_err(|e| format!("Erro consultando SystemInfo DVRIP: {e}"))?;
    let resp = recv_packet(&mut stream).await?;
    Ok(resp.json)
}

pub fn build_xmeye_rtsp_url(
    host: &str,
    rtsp_port: u16,
    username: &str,
    password: &str,
    channel: u16,
    stream: u8,
) -> String {
    let user = if username.is_empty() { "admin" } else { username };
    format!(
        "rtsp://{host}:{rtsp_port}/user={user}&password={password}&channel={channel}&stream={stream}.sdp"
    )
}

pub async fn ptz_command(
    camera: &Camera,
    command: &str,
    preset: i64,
    step: i64,
    stop: bool,
    duration_ms: u64,
) -> Result<(), String> {
    let port = if camera.port == 0 || camera.port == 554 {
        34567
    } else {
        camera.port
    };
    let (mut stream, session_id) =
        login_session(camera.host.trim(), port, &camera.username, &camera.password).await?;
    let ch = camera.channel.saturating_sub(1);
    let payload = json!({
        "Name": "OPPTZControl",
        "OPPTZControl": {
            "Command": command,
            "Parameter": {
                "AUX": { "Number": 0, "Status": "On" },
                "Channel": ch,
                "MenuOpts": "Enter",
                "POINT": { "bottom": 0, "left": 0, "right": 0, "top": 0 },
                "Pattern": "SetBegin",
                "Preset": preset,
                "Step": step.clamp(1, 8),
                "Tour": 0
            }
        },
        "SessionID": format!("0x{session_id:08X}"),
    });
    let pkt = encode_packet(session_id, 1, MSG_PTZ_REQ, &payload);
    stream
        .write_all(&pkt)
        .await
        .map_err(|e| format!("Erro enviando comando PTZ DVRIP: {e}"))?;
    let _ = recv_packet(&mut stream).await;

    if stop {
        let wait_ms = duration_ms.clamp(80, 3000);
        tokio::time::sleep(Duration::from_millis(wait_ms)).await;
        let stop_payload = json!({
            "Name": "OPPTZControl",
            "OPPTZControl": {
                "Command": command,
                "Parameter": {
                    "AUX": { "Number": 0, "Status": "Off" },
                    "Channel": ch,
                    "MenuOpts": "Enter",
                    "POINT": { "bottom": 0, "left": 0, "right": 0, "top": 0 },
                    "Pattern": "SetBegin",
                    "Preset": -1,
                    "Step": 0,
                    "Tour": 0
                }
            },
            "SessionID": format!("0x{session_id:08X}"),
        });
        let stop_pkt = encode_packet(session_id, 2, MSG_PTZ_REQ, &stop_payload);
        let _ = stream.write_all(&stop_pkt).await;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sofia_hash_is_8_alphanumeric_chars() {
        let h_empty = sofia_hash("");
        assert_eq!(h_empty.len(), 8);
        assert!(h_empty.chars().all(|c| c.is_ascii_alphanumeric()));
        // Known Sofia hash for empty password ("tlJwpbo6")
        assert_eq!(h_empty, "tlJwpbo6");
    }

    #[test]
    fn packet_header_layout_is_valid() {
        let pkt = encode_packet(0x1234, 7, MSG_LOGIN_REQ, &json!({"UserName": "admin"}));
        assert_eq!(pkt[0], 0xFF);
        assert_eq!(u32::from_le_bytes([pkt[4], pkt[5], pkt[6], pkt[7]]), 0x1234);
        assert_eq!(u32::from_le_bytes([pkt[8], pkt[9], pkt[10], pkt[11]]), 7);
        assert_eq!(u16::from_le_bytes([pkt[14], pkt[15]]), MSG_LOGIN_REQ);
        let body_len = u32::from_le_bytes([pkt[16], pkt[17], pkt[18], pkt[19]]) as usize;
        assert_eq!(pkt.len(), 20 + body_len);
        assert_eq!(pkt[pkt.len() - 1], 0);
    }
}
