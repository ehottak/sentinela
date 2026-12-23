pub mod dvrip;
pub mod onvif;

use crate::models::{Camera, CameraProtocol, inject_credentials_into_url};

#[derive(Debug, Clone)]
pub struct ResolvedStream {
    pub main_url: String,
    pub sub_url: Option<String>,
    pub ptz_mode: String,
    pub ptz_supported: bool,
    pub is_test_pattern: bool,
}

pub async fn resolve_camera_stream(camera: &Camera) -> Result<ResolvedStream, String> {
    match camera.protocol {
        CameraProtocol::TestPattern => Ok(ResolvedStream {
            main_url: "lavfi:testsrc2".to_string(),
            sub_url: None,
            ptz_mode: "virtual".to_string(),
            ptz_supported: true,
            is_test_pattern: true,
        }),
        CameraProtocol::Rtsp => {
            if camera.rtsp_url.trim().is_empty() {
                if camera.host.trim().is_empty() {
                    return Err("Informe a URL RTSP ou o host da câmera.".to_string());
                }
                let built = format!(
                    "rtsp://{}:{}/stream1",
                    camera.host.trim(),
                    if camera.port == 0 { 554 } else { camera.port }
                );
                let main_url =
                    inject_credentials_into_url(&built, &camera.username, &camera.password);
                return Ok(ResolvedStream {
                    main_url,
                    sub_url: if camera.substream_url.trim().is_empty() {
                        None
                    } else {
                        Some(inject_credentials_into_url(
                            &camera.substream_url,
                            &camera.username,
                            &camera.password,
                        ))
                    },
                    ptz_mode: if camera.ptz_enabled && !camera.onvif_xaddr.is_empty() {
                        "onvif".to_string()
                    } else if camera.ptz_enabled {
                        "virtual".to_string()
                    } else {
                        "none".to_string()
                    },
                    ptz_supported: camera.ptz_enabled,
                    is_test_pattern: false,
                });
            }

            let main_url =
                inject_credentials_into_url(&camera.rtsp_url, &camera.username, &camera.password);
            let sub_url = if camera.substream_url.trim().is_empty() {
                None
            } else {
                Some(inject_credentials_into_url(
                    &camera.substream_url,
                    &camera.username,
                    &camera.password,
                ))
            };
            let ptz_mode = if !camera.onvif_xaddr.trim().is_empty() {
                "onvif".to_string()
            } else if camera.ptz_enabled {
                "virtual".to_string()
            } else {
                "none".to_string()
            };
            Ok(ResolvedStream {
                main_url,
                sub_url,
                ptz_supported: camera.ptz_enabled || !camera.onvif_xaddr.trim().is_empty(),
                ptz_mode,
                is_test_pattern: false,
            })
        }
        CameraProtocol::Onvif => {
            if !camera.rtsp_url.trim().is_empty() {
                let main_url = inject_credentials_into_url(
                    &camera.rtsp_url,
                    &camera.username,
                    &camera.password,
                );
                let sub_url = if camera.substream_url.trim().is_empty() {
                    None
                } else {
                    Some(inject_credentials_into_url(
                        &camera.substream_url,
                        &camera.username,
                        &camera.password,
                    ))
                };
                return Ok(ResolvedStream {
                    main_url,
                    sub_url,
                    ptz_supported: camera.ptz_enabled || !camera.onvif_xaddr.trim().is_empty(),
                    ptz_mode: "onvif".to_string(),
                    is_test_pattern: false,
                });
            }

            let xaddr = onvif::effective_xaddr(camera);
            if xaddr.is_empty() {
                return Err("Informe o endereço ONVIF (xaddr) ou host/porta.".to_string());
            }

            let info = onvif::probe_device(
                &xaddr,
                &camera.username,
                &camera.password,
                if camera.onvif_profile_token.trim().is_empty() {
                    None
                } else {
                    Some(camera.onvif_profile_token.as_str())
                },
            )
            .await?;

            let main_url = info
                .main_rtsp_url
                .ok_or_else(|| "Câmera ONVIF não retornou URI RTSP principal.".to_string())?;

            Ok(ResolvedStream {
                main_url,
                sub_url: info.sub_rtsp_url,
                ptz_supported: info.ptz_supported || camera.ptz_enabled,
                ptz_mode: if info.ptz_supported {
                    "onvif".to_string()
                } else if camera.ptz_enabled {
                    "virtual".to_string()
                } else {
                    "none".to_string()
                },
                is_test_pattern: false,
            })
        }
        CameraProtocol::Dvrip => {
            if !camera.rtsp_url.trim().is_empty() && !camera.rtsp_url.contains("password=SENHA") {
                let main_url = inject_credentials_into_url(
                    &camera.rtsp_url,
                    &camera.username,
                    &camera.password,
                );
                let derived_sub = if camera.substream_url.trim().is_empty() {
                    if main_url.contains("stream=0.sdp") {
                        Some(main_url.replace("stream=0.sdp", "stream=1.sdp"))
                    } else {
                        None
                    }
                } else {
                    Some(camera.substream_url.clone())
                };
                return Ok(ResolvedStream {
                    main_url,
                    sub_url: derived_sub,
                    ptz_supported: true,
                    ptz_mode: "dvrip".to_string(),
                    is_test_pattern: false,
                });
            }

            if camera.host.trim().is_empty() {
                return Err("Informe o IP/host da câmera DVRIP (porta 34567).".to_string());
            }
            let dvrip_port = if camera.port == 0 || camera.port == 554 {
                34567
            } else {
                camera.port
            };
            let rtsp_port = dvrip::probe_rtsp_port(
                camera.host.trim(),
                dvrip_port,
                &camera.username,
                &camera.password,
            )
            .await
            .unwrap_or(554);

            let ch = camera.channel.max(1);
            let main_url = dvrip::build_xmeye_rtsp_url(
                camera.host.trim(),
                rtsp_port,
                &camera.username,
                &camera.password,
                ch,
                0,
            );
            let sub_url = dvrip::build_xmeye_rtsp_url(
                camera.host.trim(),
                rtsp_port,
                &camera.username,
                &camera.password,
                ch,
                1,
            );

            Ok(ResolvedStream {
                main_url,
                sub_url: Some(sub_url),
                ptz_supported: true,
                ptz_mode: "dvrip".to_string(),
                is_test_pattern: false,
            })
        }
        CameraProtocol::P2pBridge => {
            if camera.rtsp_url.trim().is_empty() {
                return Err(format!(
                    "Modo P2P/Nuvem (ID: '{}') requer um bridge RTSP local/SDK do fabricante configurado no campo URL RTSP. Protocolos diretos 100% locais são RTSP, ONVIF e DVRIP (34567).",
                    camera.p2p_cloud_id
                ));
            }
            let main_url =
                inject_credentials_into_url(&camera.rtsp_url, &camera.username, &camera.password);
            Ok(ResolvedStream {
                main_url,
                sub_url: if camera.substream_url.trim().is_empty() {
                    None
                } else {
                    Some(camera.substream_url.clone())
                },
                ptz_supported: camera.ptz_enabled,
                ptz_mode: if camera.ptz_enabled && !camera.onvif_xaddr.trim().is_empty() {
                    "onvif".to_string()
                } else {
                    "none".to_string()
                },
                is_test_pattern: false,
            })
        }
    }
}

pub fn suggested_rtsp_urls(ip: &str, ports: &[u16]) -> Vec<String> {
    let mut urls = Vec::new();
    let rtsp_port = if ports.contains(&554) {
        554
    } else if ports.contains(&8554) {
        8554
    } else {
        554
    };

    if ports.contains(&34567) {
        urls.push(format!(
            "rtsp://{ip}:{rtsp_port}/user=admin&password=SENHA&channel=1&stream=0.sdp"
        ));
    }
    if ports.contains(&37777) {
        urls.push(format!(
            "rtsp://admin:SENHA@{ip}:{rtsp_port}/cam/realmonitor?channel=1&subtype=0"
        ));
    }
    urls.push(format!(
        "rtsp://admin:SENHA@{ip}:{rtsp_port}/Streaming/Channels/101"
    ));
    urls.push(format!(
        "rtsp://admin:SENHA@{ip}:{rtsp_port}/cam/realmonitor?channel=1&subtype=0"
    ));
    urls.push(format!("rtsp://admin:SENHA@{ip}:{rtsp_port}/stream1"));
    urls.push(format!("rtsp://admin:SENHA@{ip}:{rtsp_port}/onvif1"));
    urls
}
