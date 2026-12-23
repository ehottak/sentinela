use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use chrono::{DateTime, Utc};
use quick_xml::Reader;
use quick_xml::events::Event;
use rand::RngCore;
use reqwest::Client;
use serde::Serialize;
use sha1::{Digest, Sha1};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::TcpStream;
use tokio::sync::Semaphore;
use tokio::time::timeout;
use url::Url;

use crate::drivers::suggested_rtsp_urls;
use crate::models::{Camera, DiscoveredDevice, PtzPreset, inject_credentials_into_url};

const WS_DISCOVERY_ADDR: &str = "239.255.255.250:3702";
const COMMON_CAMERA_PORTS: &[u16] = &[554, 8554, 80, 8000, 8080, 8899, 34567, 37777];

#[derive(Debug, Clone, Serialize)]
pub struct OnvifProfileInfo {
    pub token: String,
    pub name: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub has_ptz: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct OnvifProbeResult {
    pub xaddr: String,
    pub media_url: Option<String>,
    pub ptz_url: Option<String>,
    pub profiles: Vec<OnvifProfileInfo>,
    pub main_rtsp_url: Option<String>,
    pub sub_rtsp_url: Option<String>,
    pub snapshot_url: Option<String>,
    pub ptz_supported: bool,
}

pub fn effective_xaddr(camera: &Camera) -> String {
    let trimmed = camera.onvif_xaddr.trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    if camera.host.trim().is_empty() {
        return String::new();
    }
    let port = if camera.port == 0 || camera.port == 554 {
        80
    } else {
        camera.port
    };
    format!("http://{}:{}/onvif/device_service", camera.host.trim(), port)
}

fn http_client() -> Result<Client, String> {
    Client::builder()
        .timeout(Duration::from_secs(6))
        .danger_accept_invalid_certs(true)
        .build()
        .map_err(|e| format!("Falha ao criar cliente HTTP ONVIF: {e}"))
}

fn build_ws_security_header(username: &str, password: &str, now: DateTime<Utc>) -> String {
    if username.is_empty() {
        return String::new();
    }
    let mut nonce = [0u8; 16];
    rand::rng().fill_bytes(&mut nonce);
    let created = now.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();

    let mut hasher = Sha1::new();
    hasher.update(nonce);
    hasher.update(created.as_bytes());
    hasher.update(password.as_bytes());
    let digest = BASE64.encode(hasher.finalize());
    let nonce_b64 = BASE64.encode(nonce);

    format!(
        r#"<s:Header><Security xmlns="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd"><UsernameToken><Username>{}</Username><Password Type="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-username-token-profile-1.0#PasswordDigest">{}</Password><Nonce EncodingType="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-soap-message-security-1.0#Base64Binary">{}</Nonce><Created xmlns="http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd">{}</Created></UsernameToken></Security></s:Header>"#,
        xml_escape(username),
        digest,
        nonce_b64,
        created
    )
}

fn build_soap_envelope(
    username: &str,
    password: &str,
    now: DateTime<Utc>,
    body: &str,
) -> String {
    let header = build_ws_security_header(username, password, now);
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?><s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" xmlns:tds="http://www.onvif.org/ver10/device/wsdl" xmlns:trt="http://www.onvif.org/ver10/media/wsdl" xmlns:tptz="http://www.onvif.org/ver20/ptz/wsdl" xmlns:tt="http://www.onvif.org/ver10/schema">{header}<s:Body>{body}</s:Body></s:Envelope>"#
    )
}

async fn soap_call(
    client: &Client,
    url: &str,
    action: &str,
    username: &str,
    password: &str,
    body: &str,
    time_offset_secs: i64,
) -> Result<String, String> {
    let now = Utc::now() + chrono::Duration::seconds(time_offset_secs);
    let envelope = build_soap_envelope(username, password, now, body);
    let content_type = format!(
        "application/soap+xml; charset=utf-8; action=\"{action}\""
    );

    let mut req = client
        .post(url)
        .header("Content-Type", content_type)
        .body(envelope.clone());
    if !username.is_empty() {
        req = req.basic_auth(username, Some(password));
    }

    let resp = req
        .send()
        .await
        .map_err(|e| format!("Erro ONVIF ao acessar {url}: {e}"))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("Erro ao ler resposta ONVIF: {e}"))?;

    if !status.is_success() {
        let fault = extract_first_text(&text, "Text")
            .or_else(|| extract_first_text(&text, "Reason"))
            .unwrap_or_else(|| format!("HTTP {status}"));
        return Err(format!("Falha ONVIF ({status}): {fault}"));
    }

    Ok(text)
}

async fn fetch_time_offset_secs(client: &Client, xaddr: &str) -> i64 {
    let body = r#"<tds:GetSystemDateAndTime/>"#;
    let Ok(xml) = soap_call(
        client,
        xaddr,
        "http://www.onvif.org/ver10/device/wsdl/GetSystemDateAndTime",
        "",
        "",
        body,
        0,
    )
    .await
    else {
        return 0;
    };

    let year = extract_first_text(&xml, "Year").and_then(|s| s.parse::<i32>().ok());
    let month = extract_first_text(&xml, "Month").and_then(|s| s.parse::<u32>().ok());
    let day = extract_first_text(&xml, "Day").and_then(|s| s.parse::<u32>().ok());
    let hour = extract_first_text(&xml, "Hour").and_then(|s| s.parse::<u32>().ok());
    let minute = extract_first_text(&xml, "Minute").and_then(|s| s.parse::<u32>().ok());
    let second = extract_first_text(&xml, "Second").and_then(|s| s.parse::<u32>().ok());

    if let (Some(y), Some(mo), Some(d), Some(h), Some(mi), Some(se)) =
        (year, month, day, hour, minute, second)
    {
        if let Some(naive) = chrono::NaiveDate::from_ymd_opt(y, mo, d)
            .and_then(|dt| dt.and_hms_opt(h, mi, se))
        {
            let cam_dt = DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc);
            return (cam_dt - Utc::now()).num_seconds();
        }
    }
    0
}

fn rewrite_service_host(service_url: &str, base_xaddr: &str) -> String {
    let Ok(mut svc) = Url::parse(service_url) else {
        return service_url.to_string();
    };
    let Ok(base) = Url::parse(base_xaddr) else {
        return service_url.to_string();
    };
    if let Some(host) = base.host_str() {
        if svc.host_str() != Some(host) {
            let _ = svc.set_host(Some(host));
            if let Some(port) = base.port() {
                let _ = svc.set_port(Some(port));
            }
        }
    }
    svc.to_string()
}

pub async fn get_service_urls(
    xaddr: &str,
    username: &str,
    password: &str,
) -> Result<(String, Option<String>, i64), String> {
    let client = http_client()?;
    let offset = fetch_time_offset_secs(&client, xaddr).await;

    let caps_body = r#"<tds:GetCapabilities><tds:Category>All</tds:Category></tds:GetCapabilities>"#;
    let xml = soap_call(
        &client,
        xaddr,
        "http://www.onvif.org/ver10/device/wsdl/GetCapabilities",
        username,
        password,
        caps_body,
        offset,
    )
    .await?;

    let media_url = extract_section_tag(&xml, "Media", "XAddr")
        .map(|u| rewrite_service_host(&u, xaddr))
        .unwrap_or_else(|| xaddr.to_string());
    let ptz_url =
        extract_section_tag(&xml, "PTZ", "XAddr").map(|u| rewrite_service_host(&u, xaddr));

    Ok((media_url, ptz_url, offset))
}

pub async fn probe_device(
    xaddr: &str,
    username: &str,
    password: &str,
    preferred_profile: Option<&str>,
) -> Result<OnvifProbeResult, String> {
    let client = http_client()?;
    let (media_url, ptz_url, offset) = get_service_urls(xaddr, username, password).await?;

    let profiles_xml = soap_call(
        &client,
        &media_url,
        "http://www.onvif.org/ver10/media/wsdl/GetProfiles",
        username,
        password,
        r#"<trt:GetProfiles/>"#,
        offset,
    )
    .await?;

    let profiles = parse_profiles(&profiles_xml);
    if profiles.is_empty() {
        return Err("Nenhum perfil ONVIF retornado pela câmera.".to_string());
    }

    let main_profile = preferred_profile
        .and_then(|tok| profiles.iter().find(|p| p.token == tok))
        .unwrap_or(&profiles[0]);
    let sub_profile = profiles
        .iter()
        .find(|p| p.token != main_profile.token)
        .or(None);

    let main_rtsp_url = get_stream_uri(
        &client,
        &media_url,
        username,
        password,
        &main_profile.token,
        offset,
    )
    .await
    .ok()
    .map(|u| inject_credentials_into_url(&u, username, password));

    let sub_rtsp_url = if let Some(sp) = sub_profile {
        get_stream_uri(&client, &media_url, username, password, &sp.token, offset)
            .await
            .ok()
            .map(|u| inject_credentials_into_url(&u, username, password))
    } else {
        None
    };

    let snapshot_url = get_snapshot_uri(
        &client,
        &media_url,
        username,
        password,
        &main_profile.token,
        offset,
    )
    .await
    .ok()
    .map(|u| inject_credentials_into_url(&u, username, password));

    let ptz_supported = ptz_url.is_some() && profiles.iter().any(|p| p.has_ptz);

    Ok(OnvifProbeResult {
        xaddr: xaddr.to_string(),
        media_url: Some(media_url),
        ptz_url,
        profiles,
        main_rtsp_url,
        sub_rtsp_url,
        snapshot_url,
        ptz_supported,
    })
}

async fn get_stream_uri(
    client: &Client,
    media_url: &str,
    username: &str,
    password: &str,
    profile_token: &str,
    offset: i64,
) -> Result<String, String> {
    let body = format!(
        r#"<trt:GetStreamUri><trt:StreamSetup><tt:Stream>RTP-Unicast</tt:Stream><tt:Transport><tt:Protocol>RTSP</tt:Protocol></tt:Transport></trt:StreamSetup><trt:ProfileToken>{}</trt:ProfileToken></trt:GetStreamUri>"#,
        xml_escape(profile_token)
    );
    let xml = soap_call(
        client,
        media_url,
        "http://www.onvif.org/ver10/media/wsdl/GetStreamUri",
        username,
        password,
        &body,
        offset,
    )
    .await?;

    extract_first_text(&xml, "Uri").ok_or_else(|| "Resposta GetStreamUri sem <Uri>.".to_string())
}

async fn get_snapshot_uri(
    client: &Client,
    media_url: &str,
    username: &str,
    password: &str,
    profile_token: &str,
    offset: i64,
) -> Result<String, String> {
    let body = format!(
        r#"<trt:GetSnapshotUri><trt:ProfileToken>{}</trt:ProfileToken></trt:GetSnapshotUri>"#,
        xml_escape(profile_token)
    );
    let xml = soap_call(
        client,
        media_url,
        "http://www.onvif.org/ver10/media/wsdl/GetSnapshotUri",
        username,
        password,
        &body,
        offset,
    )
    .await?;

    extract_first_text(&xml, "Uri")
        .ok_or_else(|| "Resposta GetSnapshotUri sem <Uri>.".to_string())
}

async fn resolve_ptz_target(camera: &Camera) -> Result<(Client, String, String, i64), String> {
    let xaddr = effective_xaddr(camera);
    if xaddr.is_empty() {
        return Err("Câmera não possui endereço ONVIF configurado.".to_string());
    }
    let client = http_client()?;
    let (media_url, ptz_url, offset) =
        get_service_urls(&xaddr, &camera.username, &camera.password).await?;
    let ptz_url = ptz_url.unwrap_or_else(|| xaddr.clone());

    let profile_token = if !camera.onvif_profile_token.trim().is_empty() {
        camera.onvif_profile_token.trim().to_string()
    } else {
        let profiles_xml = soap_call(
            &client,
            &media_url,
            "http://www.onvif.org/ver10/media/wsdl/GetProfiles",
            &camera.username,
            &camera.password,
            r#"<trt:GetProfiles/>"#,
            offset,
        )
        .await?;
        let profiles = parse_profiles(&profiles_xml);
        profiles
            .iter()
            .find(|p| p.has_ptz)
            .or_else(|| profiles.first())
            .map(|p| p.token.clone())
            .ok_or_else(|| "Nenhum perfil ONVIF encontrado para PTZ.".to_string())?
    };

    Ok((client, ptz_url, profile_token, offset))
}

pub async fn ptz_continuous_move(
    camera: &Camera,
    pan: f32,
    tilt: f32,
    zoom: f32,
    duration_ms: u64,
) -> Result<(), String> {
    let (client, ptz_url, token, offset) = resolve_ptz_target(camera).await?;
    let p = pan.clamp(-1.0, 1.0);
    let t = tilt.clamp(-1.0, 1.0);
    let z = zoom.clamp(-1.0, 1.0);
    let body = format!(
        r#"<tptz:ContinuousMove><tptz:ProfileToken>{}</tptz:ProfileToken><tptz:Velocity><tt:PanTilt x="{p:.3}" y="{t:.3}"/><tt:Zoom x="{z:.3}"/></tptz:Velocity></tptz:ContinuousMove>"#,
        xml_escape(&token)
    );
    soap_call(
        &client,
        &ptz_url,
        "http://www.onvif.org/ver20/ptz/wsdl/ContinuousMove",
        &camera.username,
        &camera.password,
        &body,
        offset,
    )
    .await?;

    if duration_ms > 0 {
        let dur = duration_ms.min(5000);
        let cam_clone = camera.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(dur)).await;
            let _ = ptz_stop_inner(&client, &ptz_url, &token, &cam_clone.username, &cam_clone.password, offset).await;
        });
    }
    Ok(())
}

async fn ptz_stop_inner(
    client: &Client,
    ptz_url: &str,
    token: &str,
    username: &str,
    password: &str,
    offset: i64,
) -> Result<(), String> {
    let body = format!(
        r#"<tptz:Stop><tptz:ProfileToken>{}</tptz:ProfileToken><tptz:PanTilt>true</tptz:PanTilt><tptz:Zoom>true</tptz:Zoom></tptz:Stop>"#,
        xml_escape(token)
    );
    soap_call(
        client,
        ptz_url,
        "http://www.onvif.org/ver20/ptz/wsdl/Stop",
        username,
        password,
        &body,
        offset,
    )
    .await?;
    Ok(())
}

pub async fn ptz_stop(camera: &Camera) -> Result<(), String> {
    let (client, ptz_url, token, offset) = resolve_ptz_target(camera).await?;
    ptz_stop_inner(&client, &ptz_url, &token, &camera.username, &camera.password, offset).await
}

pub async fn ptz_get_presets(camera: &Camera) -> Result<Vec<PtzPreset>, String> {
    let (client, ptz_url, token, offset) = resolve_ptz_target(camera).await?;
    let body = format!(
        r#"<tptz:GetPresets><tptz:ProfileToken>{}</tptz:ProfileToken></tptz:GetPresets>"#,
        xml_escape(&token)
    );
    let xml = soap_call(
        &client,
        &ptz_url,
        "http://www.onvif.org/ver20/ptz/wsdl/GetPresets",
        &camera.username,
        &camera.password,
        &body,
        offset,
    )
    .await?;
    Ok(parse_presets(&xml))
}

pub async fn ptz_goto_preset(camera: &Camera, preset_token: &str) -> Result<(), String> {
    let (client, ptz_url, token, offset) = resolve_ptz_target(camera).await?;
    let body = format!(
        r#"<tptz:GotoPreset><tptz:ProfileToken>{}</tptz:ProfileToken><tptz:PresetToken>{}</tptz:PresetToken></tptz:GotoPreset>"#,
        xml_escape(&token),
        xml_escape(preset_token)
    );
    soap_call(
        &client,
        &ptz_url,
        "http://www.onvif.org/ver20/ptz/wsdl/GotoPreset",
        &camera.username,
        &camera.password,
        &body,
        offset,
    )
    .await?;
    Ok(())
}

pub async fn ptz_set_preset(camera: &Camera, name: &str) -> Result<String, String> {
    let (client, ptz_url, token, offset) = resolve_ptz_target(camera).await?;
    let body = format!(
        r#"<tptz:SetPreset><tptz:ProfileToken>{}</tptz:ProfileToken><tptz:PresetName>{}</tptz:PresetName></tptz:SetPreset>"#,
        xml_escape(&token),
        xml_escape(name)
    );
    let xml = soap_call(
        &client,
        &ptz_url,
        "http://www.onvif.org/ver20/ptz/wsdl/SetPreset",
        &camera.username,
        &camera.password,
        &body,
        offset,
    )
    .await?;
    Ok(extract_first_text(&xml, "PresetToken").unwrap_or_else(|| name.to_string()))
}

pub async fn ptz_remove_preset(camera: &Camera, preset_token: &str) -> Result<(), String> {
    let (client, ptz_url, token, offset) = resolve_ptz_target(camera).await?;
    let body = format!(
        r#"<tptz:RemovePreset><tptz:ProfileToken>{}</tptz:ProfileToken><tptz:PresetToken>{}</tptz:PresetToken></tptz:RemovePreset>"#,
        xml_escape(&token),
        xml_escape(preset_token)
    );
    soap_call(
        &client,
        &ptz_url,
        "http://www.onvif.org/ver20/ptz/wsdl/RemovePreset",
        &camera.username,
        &camera.password,
        &body,
        offset,
    )
    .await?;
    Ok(())
}

pub async fn ptz_goto_home(camera: &Camera) -> Result<(), String> {
    let (client, ptz_url, token, offset) = resolve_ptz_target(camera).await?;
    let body = format!(
        r#"<tptz:GotoHomePosition><tptz:ProfileToken>{}</tptz:ProfileToken></tptz:GotoHomePosition>"#,
        xml_escape(&token)
    );
    soap_call(
        &client,
        &ptz_url,
        "http://www.onvif.org/ver20/ptz/wsdl/GotoHomePosition",
        &camera.username,
        &camera.password,
        &body,
        offset,
    )
    .await?;
    Ok(())
}

pub async fn discover_cameras(scan_lan: bool) -> Vec<DiscoveredDevice> {
    let mut devices: BTreeMap<String, DiscoveredDevice> = BTreeMap::new();

    // 1. ONVIF WS-Discovery multicast probe
    let ws_found = tokio::task::spawn_blocking(ws_discovery_probe)
        .await
        .unwrap_or_default();
    for dev in ws_found {
        devices.insert(dev.ip.clone(), dev);
    }

    // 2. Fast LAN port probe fallback for non-multicast / XMeye / RTSP cameras
    if scan_lan {
        if let Some(local_ip) = detect_local_ipv4() {
            let octets = local_ip.octets();
            let prefix = format!("{}.{}.{}", octets[0], octets[1], octets[2]);
            let scanned = scan_subnet_ports(&prefix, COMMON_CAMERA_PORTS).await;
            for (ip, ports) in scanned {
                let entry = devices.entry(ip.clone()).or_insert_with(|| DiscoveredDevice {
                    ip: ip.clone(),
                    ports: Vec::new(),
                    protocols: Vec::new(),
                    onvif_xaddrs: Vec::new(),
                    manufacturer: None,
                    model: None,
                    name: None,
                    suggested_rtsp_urls: Vec::new(),
                });
                for p in ports {
                    if !entry.ports.contains(&p) {
                        entry.ports.push(p);
                    }
                }
                entry.ports.sort();
                if (entry.ports.contains(&554) || entry.ports.contains(&8554))
                    && !entry.protocols.contains(&"rtsp".to_string())
                {
                    entry.protocols.push("rtsp".to_string());
                }
                if entry.ports.contains(&34567) && !entry.protocols.contains(&"dvrip".to_string()) {
                    entry.protocols.push("dvrip".to_string());
                }
                if (entry.ports.contains(&8899)
                    || entry.ports.contains(&8000)
                    || entry.ports.contains(&8080)
                    || entry.ports.contains(&80))
                    && entry.onvif_xaddrs.is_empty()
                {
                    let onvif_port = if entry.ports.contains(&8899) {
                        8899
                    } else if entry.ports.contains(&8080) {
                        8080
                    } else if entry.ports.contains(&8000) {
                        8000
                    } else {
                        80
                    };
                    entry
                        .onvif_xaddrs
                        .push(format!("http://{ip}:{onvif_port}/onvif/device_service"));
                }
            }
        }
    }

    devices
        .into_values()
        .map(|mut d| {
            d.suggested_rtsp_urls = suggested_rtsp_urls(&d.ip, &d.ports);
            d
        })
        .collect()
}

fn ws_discovery_probe() -> Vec<DiscoveredDevice> {
    let mut found: HashMap<String, DiscoveredDevice> = HashMap::new();
    let msg_id = uuid::Uuid::new_v4();
    let probe = format!(
        r#"<?xml version="1.0" encoding="utf-8"?><e:Envelope xmlns:e="http://www.w3.org/2003/05/soap-envelope" xmlns:w="http://schemas.xmlsoap.org/ws/2004/08/addressing" xmlns:d="http://schemas.xmlsoap.org/ws/2005/04/discovery" xmlns:dn="http://www.onvif.org/ver10/network/wsdl"><e:Header><w:MessageID>uuid:{msg_id}</w:MessageID><w:To e:mustUnderstand="true">urn:schemas-xmlsoap-org:ws:2005:04:discovery</w:To><w:Action a:mustUnderstand="true" xmlns:a="http://schemas.xmlsoap.org/ws/2004/08/addressing">http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</w:Action></e:Header><e:Body><d:Probe><d:Types>dn:NetworkVideoTransmitter</d:Types></d:Probe></e:Body></e:Envelope>"#
    );

    let Ok(socket) = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)) else {
        return Vec::new();
    };
    let _ = socket.set_reuse_address(true);
    let _ = socket.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = socket.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0).into());
    let udp: UdpSocket = socket.into();

    let target: SocketAddr = WS_DISCOVERY_ADDR.parse().unwrap();
    let _ = udp.send_to(probe.as_bytes(), target);
    let _ = udp.send_to(probe.as_bytes(), target);

    let start = std::time::Instant::now();
    let mut buf = [0u8; 8192];
    while start.elapsed() < Duration::from_secs(2) {
        match udp.recv_from(&mut buf) {
            Ok((len, addr)) => {
                let text = String::from_utf8_lossy(&buf[..len]);
                let ip = match addr.ip() {
                    IpAddr::V4(v4) => v4.to_string(),
                    IpAddr::V6(v6) => v6.to_string(),
                };
                let xaddrs_raw = extract_first_text(&text, "XAddrs").unwrap_or_default();
                let xaddrs: Vec<String> = xaddrs_raw
                    .split_whitespace()
                    .map(|s| s.to_string())
                    .collect();
                let scopes = extract_first_text(&text, "Scopes").unwrap_or_default();

                let mut model = None;
                let mut name = None;
                let mut manufacturer = None;
                for scope in scopes.split_whitespace() {
                    if let Some(rest) = scope.split("onvif://www.onvif.org/hardware/").nth(1) {
                        model = Some(url_decode_simple(rest));
                    } else if let Some(rest) = scope.split("onvif://www.onvif.org/name/").nth(1) {
                        name = Some(url_decode_simple(rest));
                    } else if let Some(rest) =
                        scope.split("onvif://www.onvif.org/manufacturer/").nth(1)
                    {
                        manufacturer = Some(url_decode_simple(rest));
                    }
                }

                let mut ports = Vec::new();
                for x in &xaddrs {
                    if let Ok(u) = Url::parse(x) {
                        let p = u.port_or_known_default().unwrap_or(80);
                        if !ports.contains(&p) {
                            ports.push(p);
                        }
                    }
                }

                let entry = found.entry(ip.clone()).or_insert_with(|| DiscoveredDevice {
                    ip,
                    ports: Vec::new(),
                    protocols: vec!["onvif".to_string()],
                    onvif_xaddrs: Vec::new(),
                    manufacturer: None,
                    model: None,
                    name: None,
                    suggested_rtsp_urls: Vec::new(),
                });
                for p in ports {
                    if !entry.ports.contains(&p) {
                        entry.ports.push(p);
                    }
                }
                for x in xaddrs {
                    if !entry.onvif_xaddrs.contains(&x) {
                        entry.onvif_xaddrs.push(x);
                    }
                }
                if entry.model.is_none() {
                    entry.model = model;
                }
                if entry.name.is_none() {
                    entry.name = name;
                }
                if entry.manufacturer.is_none() {
                    entry.manufacturer = manufacturer;
                }
            }
            Err(_) => {
                if start.elapsed() >= Duration::from_secs(2) {
                    break;
                }
            }
        }
    }

    found.into_values().collect()
}

fn detect_local_ipv4() -> Option<Ipv4Addr> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    match sock.local_addr().ok()?.ip() {
        IpAddr::V4(v4) if !v4.is_loopback() => Some(v4),
        _ => None,
    }
}

async fn scan_subnet_ports(prefix: &str, ports: &[u16]) -> HashMap<String, Vec<u16>> {
    let sem = Arc::new(Semaphore::new(96));
    let mut handles = Vec::new();
    for host in 1..=254u8 {
        let ip = format!("{prefix}.{host}");
        for &port in ports {
            let ip_c = ip.clone();
            let sem_c = sem.clone();
            handles.push(tokio::spawn(async move {
                let _permit = sem_c.acquire().await.ok()?;
                let addr = format!("{ip_c}:{port}");
                match timeout(Duration::from_millis(240), TcpStream::connect(&addr)).await {
                    Ok(Ok(_)) => Some((ip_c, port)),
                    _ => None,
                }
            }));
        }
    }

    let mut found: HashMap<String, Vec<u16>> = HashMap::new();
    for h in handles {
        if let Ok(Some((ip, port))) = h.await {
            found.entry(ip).or_default().push(port);
        }
    }
    // Keep only hosts that look like cameras (RTSP, DVRIP, Dahua/Intelbras 37777, or ONVIF ports)
    found.retain(|_, ps| {
        ps.contains(&554)
            || ps.contains(&8554)
            || ps.contains(&34567)
            || ps.contains(&37777)
            || ps.contains(&8899)
            || ps.contains(&8000)
    });
    found
}

fn local_name(name: &[u8]) -> &[u8] {
    name.rsplit(|b| *b == b':').next().unwrap_or(name)
}

fn extract_first_text(xml: &str, tag: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut inside = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                if local_name(e.name().as_ref()).eq_ignore_ascii_case(tag.as_bytes()) {
                    inside = true;
                }
            }
            Ok(Event::Text(t)) if inside => {
                if let Ok(s) = t.decode() {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        return Some(trimmed.to_string());
                    }
                }
            }
            Ok(Event::End(e)) => {
                if local_name(e.name().as_ref()).eq_ignore_ascii_case(tag.as_bytes()) {
                    inside = false;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    None
}

fn extract_section_tag(xml: &str, section: &str, tag: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut in_section = false;
    let mut in_tag = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let qn = e.name();
                let ln = local_name(qn.as_ref());
                if ln.eq_ignore_ascii_case(section.as_bytes()) {
                    in_section = true;
                } else if in_section && ln.eq_ignore_ascii_case(tag.as_bytes()) {
                    in_tag = true;
                }
            }
            Ok(Event::Text(t)) if in_section && in_tag => {
                if let Ok(s) = t.decode() {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        return Some(trimmed.to_string());
                    }
                }
            }
            Ok(Event::End(e)) => {
                let qn = e.name();
                let ln = local_name(qn.as_ref());
                if ln.eq_ignore_ascii_case(tag.as_bytes()) {
                    in_tag = false;
                } else if ln.eq_ignore_ascii_case(section.as_bytes()) {
                    in_section = false;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    None
}

fn parse_profiles(xml: &str) -> Vec<OnvifProfileInfo> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut profiles = Vec::new();
    let mut current: Option<OnvifProfileInfo> = None;
    let mut in_video_enc = false;
    let mut in_name = false;
    let mut in_width = false;
    let mut in_height = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let qn = e.name();
                let ln = local_name(qn.as_ref());
                if ln.eq_ignore_ascii_case(b"Profiles") {
                    let token = e
                        .attributes()
                        .flatten()
                        .find(|a| local_name(a.key.as_ref()).eq_ignore_ascii_case(b"token"))
                        .and_then(|a| a.unescape_value().ok())
                        .map(|s| s.to_string())
                        .unwrap_or_default();
                    current = Some(OnvifProfileInfo {
                        token,
                        name: String::new(),
                        width: None,
                        height: None,
                        has_ptz: false,
                    });
                } else if current.is_some() {
                    if ln.eq_ignore_ascii_case(b"VideoEncoderConfiguration") {
                        in_video_enc = true;
                    } else if ln.eq_ignore_ascii_case(b"PTZConfiguration") {
                        if let Some(ref mut p) = current {
                            p.has_ptz = true;
                        }
                    } else if ln.eq_ignore_ascii_case(b"Name") && !in_video_enc {
                        in_name = true;
                    } else if ln.eq_ignore_ascii_case(b"Width") && in_video_enc {
                        in_width = true;
                    } else if ln.eq_ignore_ascii_case(b"Height") && in_video_enc {
                        in_height = true;
                    }
                }
            }
            Ok(Event::Empty(e)) => {
                if current.is_some()
                    && local_name(e.name().as_ref()).eq_ignore_ascii_case(b"PTZConfiguration")
                {
                    if let Some(ref mut p) = current {
                        p.has_ptz = true;
                    }
                }
            }
            Ok(Event::Text(t)) => {
                if let Some(ref mut p) = current {
                    if let Ok(s) = t.decode() {
                        let s = s.trim();
                        if in_name && p.name.is_empty() {
                            p.name = s.to_string();
                        } else if in_width && p.width.is_none() {
                            p.width = s.parse().ok();
                        } else if in_height && p.height.is_none() {
                            p.height = s.parse().ok();
                        }
                    }
                }
            }
            Ok(Event::End(e)) => {
                let qn = e.name();
                let ln = local_name(qn.as_ref());
                if ln.eq_ignore_ascii_case(b"Profiles") {
                    if let Some(mut p) = current.take() {
                        if p.name.is_empty() {
                            p.name = p.token.clone();
                        }
                        if !p.token.is_empty() {
                            profiles.push(p);
                        }
                    }
                } else if ln.eq_ignore_ascii_case(b"VideoEncoderConfiguration") {
                    in_video_enc = false;
                } else if ln.eq_ignore_ascii_case(b"Name") {
                    in_name = false;
                } else if ln.eq_ignore_ascii_case(b"Width") {
                    in_width = false;
                } else if ln.eq_ignore_ascii_case(b"Height") {
                    in_height = false;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    profiles
}

fn parse_presets(xml: &str) -> Vec<PtzPreset> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut out = Vec::new();
    let mut current: Option<PtzPreset> = None;
    let mut in_name = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let qn = e.name();
                let ln = local_name(qn.as_ref());
                if ln.eq_ignore_ascii_case(b"Preset") {
                    let token = e
                        .attributes()
                        .flatten()
                        .find(|a| local_name(a.key.as_ref()).eq_ignore_ascii_case(b"token"))
                        .and_then(|a| a.unescape_value().ok())
                        .map(|s| s.to_string())
                        .unwrap_or_default();
                    current = Some(PtzPreset {
                        token,
                        name: String::new(),
                    });
                } else if current.is_some() && ln.eq_ignore_ascii_case(b"Name") {
                    in_name = true;
                }
            }
            Ok(Event::Text(t)) if in_name => {
                if let (Some(p), Ok(s)) = (&mut current, t.decode()) {
                    p.name = s.trim().to_string();
                }
            }
            Ok(Event::End(e)) => {
                let qn = e.name();
                let ln = local_name(qn.as_ref());
                if ln.eq_ignore_ascii_case(b"Preset") {
                    if let Some(mut p) = current.take() {
                        if p.name.is_empty() {
                            p.name = format!("Preset {}", p.token);
                        }
                        if !p.token.is_empty() {
                            out.push(p);
                        }
                    }
                } else if ln.eq_ignore_ascii_case(b"Name") {
                    in_name = false;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn url_decode_simple(s: &str) -> String {
    s.replace("%20", " ").replace("%2F", "/").replace("%2f", "/")
}
