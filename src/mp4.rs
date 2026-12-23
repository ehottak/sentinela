use bytes::{Bytes, BytesMut};

#[derive(Debug, Clone)]
pub struct MoovInfo {
    pub video_track_id: Option<u32>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub has_audio: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub mime_type: String,
}

#[derive(Debug, Clone)]
pub struct MediaFragment {
    pub bytes: Bytes,
    pub is_keyframe: bool,
}

#[derive(Debug)]
pub enum Mp4Event {
    Init { bytes: Bytes, info: MoovInfo },
    Fragment(MediaFragment),
}

/// Incremental ISO BMFF box parser specialized for ffmpeg fragmented MP4 output.
pub struct Fmp4Demuxer {
    buf: BytesMut,
    ftyp: Option<Bytes>,
    init_emitted: bool,
    pending_moof: Option<Bytes>,
    video_track_id: Option<u32>,
}

impl Fmp4Demuxer {
    pub fn new() -> Self {
        Self {
            buf: BytesMut::with_capacity(256 * 1024),
            ftyp: None,
            init_emitted: false,
            pending_moof: None,
            video_track_id: None,
        }
    }

    pub fn push(&mut self, chunk: &[u8]) -> Vec<Mp4Event> {
        self.buf.extend_from_slice(chunk);
        let mut events = Vec::new();

        while let Some((box_type, box_bytes)) = self.next_box() {
            match &box_type {
                b"ftyp" => {
                    self.ftyp = Some(box_bytes);
                }
                b"moov" => {
                    let info = parse_moov(&box_bytes);
                    self.video_track_id = info.video_track_id;

                    let mut init = BytesMut::new();
                    if let Some(ftyp) = self.ftyp.take() {
                        init.extend_from_slice(&ftyp);
                    }
                    init.extend_from_slice(&box_bytes);
                    self.init_emitted = true;
                    events.push(Mp4Event::Init {
                        bytes: init.freeze(),
                        info,
                    });
                }
                b"moof" => {
                    self.pending_moof = Some(box_bytes);
                }
                b"mdat" => {
                    if let Some(moof) = self.pending_moof.take() {
                        if self.init_emitted {
                            let is_keyframe =
                                moof_contains_video_keyframe(&moof, self.video_track_id);
                            let mut frag = BytesMut::with_capacity(moof.len() + box_bytes.len());
                            frag.extend_from_slice(&moof);
                            frag.extend_from_slice(&box_bytes);
                            events.push(Mp4Event::Fragment(MediaFragment {
                                bytes: frag.freeze(),
                                is_keyframe,
                            }));
                        }
                    }
                }
                _ => {
                    // Skip sidx/free/meta/mfra etc.
                }
            }
        }

        events
    }

    fn next_box(&mut self) -> Option<([u8; 4], Bytes)> {
        if self.buf.len() < 8 {
            return None;
        }
        let size32 = u32::from_be_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]]) as u64;
        let box_type = [self.buf[4], self.buf[5], self.buf[6], self.buf[7]];

        let box_len = if size32 == 1 {
            if self.buf.len() < 16 {
                return None;
            }
            u64::from_be_bytes([
                self.buf[8],
                self.buf[9],
                self.buf[10],
                self.buf[11],
                self.buf[12],
                self.buf[13],
                self.buf[14],
                self.buf[15],
            ])
        } else if size32 == 0 {
            return None;
        } else {
            size32
        };

        if box_len < 8 || box_len > 64 * 1024 * 1024 {
            // Desync protection: drop 1 byte and try resync
            let _ = self.buf.split_to(1);
            return None;
        }

        let len = box_len as usize;
        if self.buf.len() < len {
            return None;
        }

        let raw = self.buf.split_to(len).freeze();
        Some((box_type, raw))
    }
}

fn iter_boxes(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 8 <= data.len() {
        let size32 =
            u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as u64;
        let btype = [data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]];
        let (hdr, len) = if size32 == 1 {
            if pos + 16 > data.len() {
                break;
            }
            let sz = u64::from_be_bytes([
                data[pos + 8],
                data[pos + 9],
                data[pos + 10],
                data[pos + 11],
                data[pos + 12],
                data[pos + 13],
                data[pos + 14],
                data[pos + 15],
            ]);
            (16usize, sz as usize)
        } else if size32 == 0 {
            (8usize, data.len() - pos)
        } else {
            (8usize, size32 as usize)
        };
        if len < hdr || pos + len > data.len() {
            break;
        }
        out.push((btype, &data[pos + hdr..pos + len]));
        pos += len;
    }
    out
}

pub fn parse_moov(moov_box: &[u8]) -> MoovInfo {
    let payload = if moov_box.len() > 8 {
        &moov_box[8..]
    } else {
        &[]
    };
    let mut info = MoovInfo {
        video_track_id: None,
        video_codec: None,
        audio_codec: None,
        has_audio: false,
        width: None,
        height: None,
        mime_type: "video/mp4".to_string(),
    };

    let mut codec_parts = Vec::new();

    for (btype, body) in iter_boxes(payload) {
        if &btype != b"trak" {
            continue;
        }
        let mut track_id = None;
        let mut tkhd_w = None;
        let mut tkhd_h = None;
        let mut handler: Option<[u8; 4]> = None;
        let mut stsd_payload: Option<&[u8]> = None;

        for (tb, tbody) in iter_boxes(body) {
            match &tb {
                b"tkhd" if tbody.len() >= 84 => {
                    let version = tbody[0];
                    if version == 0 && tbody.len() >= 84 {
                        track_id = Some(u32::from_be_bytes([
                            tbody[12], tbody[13], tbody[14], tbody[15],
                        ]));
                        let w = u32::from_be_bytes([tbody[76], tbody[77], tbody[78], tbody[79]])
                            >> 16;
                        let h = u32::from_be_bytes([tbody[80], tbody[81], tbody[82], tbody[83]])
                            >> 16;
                        if w > 0 && h > 0 {
                            tkhd_w = Some(w);
                            tkhd_h = Some(h);
                        }
                    } else if version == 1 && tbody.len() >= 96 {
                        track_id = Some(u32::from_be_bytes([
                            tbody[20], tbody[21], tbody[22], tbody[23],
                        ]));
                        let w = u32::from_be_bytes([tbody[88], tbody[89], tbody[90], tbody[91]])
                            >> 16;
                        let h = u32::from_be_bytes([tbody[92], tbody[93], tbody[94], tbody[95]])
                            >> 16;
                        if w > 0 && h > 0 {
                            tkhd_w = Some(w);
                            tkhd_h = Some(h);
                        }
                    }
                }
                b"mdia" => {
                    for (mb, mbody) in iter_boxes(tbody) {
                        if &mb == b"hdlr" && mbody.len() >= 12 {
                            handler = Some([mbody[8], mbody[9], mbody[10], mbody[11]]);
                        } else if &mb == b"minf" {
                            for (ib, ibody) in iter_boxes(mbody) {
                                if &ib == b"stbl" {
                                    for (sb, sbody) in iter_boxes(ibody) {
                                        if &sb == b"stsd" {
                                            stsd_payload = Some(sbody);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        if let Some(h) = handler {
            if &h == b"vide" {
                info.video_track_id = track_id;
                info.width = tkhd_w;
                info.height = tkhd_h;
                if let Some(stsd) = stsd_payload {
                    if let Some(codec) = extract_video_codec(stsd) {
                        info.video_codec = Some(codec.clone());
                        codec_parts.push(codec);
                    }
                }
            } else if &h == b"soun" {
                info.has_audio = true;
                if let Some(stsd) = stsd_payload {
                    if let Some(codec) = extract_audio_codec(stsd) {
                        info.audio_codec = Some(codec.clone());
                        codec_parts.push(codec);
                    }
                }
            }
        }
    }

    if !codec_parts.is_empty() {
        info.mime_type = format!("video/mp4; codecs=\"{}\"", codec_parts.join(","));
    }

    info
}

fn extract_video_codec(stsd_body: &[u8]) -> Option<String> {
    if stsd_body.len() < 16 {
        return None;
    }
    let entries = &stsd_body[8..];
    for (entry_type, entry_body) in iter_boxes(entries) {
        match &entry_type {
            b"avc1" | b"avc3" => {
                // VisualSampleEntry header is 78 bytes before sub-boxes
                if entry_body.len() > 78 {
                    for (sub_t, sub_b) in iter_boxes(&entry_body[78..]) {
                        if &sub_t == b"avcC" && sub_b.len() >= 4 {
                            return Some(format!(
                                "avc1.{:02x}{:02x}{:02x}",
                                sub_b[1], sub_b[2], sub_b[3]
                            ));
                        }
                    }
                }
                return Some("avc1.42e01e".to_string());
            }
            b"hvc1" | b"hev1" => {
                let tag = String::from_utf8_lossy(&entry_type).to_string();
                if entry_body.len() > 78 {
                    for (sub_t, sub_b) in iter_boxes(&entry_body[78..]) {
                        if &sub_t == b"hvcC" && sub_b.len() >= 13 {
                            // ISO/IEC 14496-15 HEVCDecoderConfigurationRecord
                            let byte1 = sub_b[1];
                            let profile_space = (byte1 >> 6) & 0x03;
                            let tier_flag = (byte1 >> 5) & 0x01;
                            let profile_idc = byte1 & 0x1F;
                            let space_ch = match profile_space {
                                1 => "A",
                                2 => "B",
                                3 => "C",
                                _ => "",
                            };
                            let tier_ch = if tier_flag == 1 { 'H' } else { 'L' };
                            let compat_rev = u32::from_be_bytes([
                                sub_b[2], sub_b[3], sub_b[4], sub_b[5],
                            ])
                            .reverse_bits();
                            let level_idc = sub_b[12];
                            return Some(format!(
                                "{tag}.{space_ch}{profile_idc}.{compat_rev:x}.{tier_ch}{level_idc}.B0"
                            ));
                        }
                    }
                }
                return Some(format!("{tag}.1.6.L150.B0"));
            }
            b"vp09" => return Some("vp09.00.10.08".to_string()),
            b"av01" => return Some("av01.0.04M.08".to_string()),
            _ => {}
        }
    }
    None
}

fn extract_audio_codec(stsd_body: &[u8]) -> Option<String> {
    if stsd_body.len() < 16 {
        return None;
    }
    let entries = &stsd_body[8..];
    for (entry_type, _) in iter_boxes(entries) {
        match &entry_type {
            b"mp4a" => return Some("mp4a.40.2".to_string()),
            b"Opus" => return Some("opus".to_string()),
            _ => {}
        }
    }
    None
}

fn moof_contains_video_keyframe(moof_box: &[u8], video_track_id: Option<u32>) -> bool {
    let payload = if moof_box.len() > 8 {
        &moov_slice(moof_box)
    } else {
        return false;
    };

    for (btype, body) in iter_boxes(payload) {
        if &btype != b"traf" {
            continue;
        }
        let mut track_id = None;
        let mut default_flags: u32 = 0;
        let mut trun_first_flags: Option<u32> = None;

        for (tb, tbody) in iter_boxes(body) {
            if &tb == b"tfhd" && tbody.len() >= 8 {
                let flags = u32::from_be_bytes([0, tbody[1], tbody[2], tbody[3]]);
                track_id = Some(u32::from_be_bytes([
                    tbody[4], tbody[5], tbody[6], tbody[7],
                ]));
                let mut offset = 8usize;
                if flags & 0x000001 != 0 {
                    offset += 8;
                }
                if flags & 0x000002 != 0 {
                    offset += 4;
                }
                if flags & 0x000008 != 0 {
                    offset += 4;
                }
                if flags & 0x000010 != 0 {
                    offset += 4;
                }
                if flags & 0x000020 != 0 && tbody.len() >= offset + 4 {
                    default_flags = u32::from_be_bytes([
                        tbody[offset],
                        tbody[offset + 1],
                        tbody[offset + 2],
                        tbody[offset + 3],
                    ]);
                }
            } else if &tb == b"trun" && tbody.len() >= 8 {
                let flags = u32::from_be_bytes([0, tbody[1], tbody[2], tbody[3]]);
                let sample_count = u32::from_be_bytes([tbody[4], tbody[5], tbody[6], tbody[7]]);
                let mut offset = 8usize;
                if flags & 0x000001 != 0 {
                    offset += 4;
                }
                if flags & 0x000004 != 0 && tbody.len() >= offset + 4 {
                    trun_first_flags = Some(u32::from_be_bytes([
                        tbody[offset],
                        tbody[offset + 1],
                        tbody[offset + 2],
                        tbody[offset + 3],
                    ]));
                } else if flags & 0x000400 != 0 && sample_count > 0 {
                    if flags & 0x000100 != 0 {
                        offset += 4;
                    }
                    if flags & 0x000200 != 0 {
                        offset += 4;
                    }
                    if tbody.len() >= offset + 4 {
                        trun_first_flags = Some(u32::from_be_bytes([
                            tbody[offset],
                            tbody[offset + 1],
                            tbody[offset + 2],
                            tbody[offset + 3],
                        ]));
                    }
                }
            }
        }

        let is_video = match (video_track_id, track_id) {
            (Some(v), Some(t)) => v == t,
            _ => true,
        };
        if is_video {
            let sample_flags = trun_first_flags.unwrap_or(default_flags);
            // Bit 16 (0x00010000) is sample_is_non_sync_sample.
            let is_non_sync = (sample_flags & 0x0001_0000) != 0;
            return !is_non_sync;
        }
    }
    false
}

#[inline]
fn moov_slice(b: &[u8]) -> &[u8] {
    &b[8..]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_box(t: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let len = (8 + payload.len()) as u32;
        let mut v = Vec::with_capacity(len as usize);
        v.extend_from_slice(&len.to_be_bytes());
        v.extend_from_slice(t);
        v.extend_from_slice(payload);
        v
    }

    #[test]
    fn demuxer_splits_init_and_fragments_across_arbitrary_chunks() {
        let ftyp = mk_box(b"ftyp", b"isom0000");
        let moov = mk_box(b"moov", b"dummy123");
        let mut tfhd = vec![0u8, 0, 0, 0x20, 0, 0, 0, 1];
        tfhd.extend_from_slice(&0x0200_0000u32.to_be_bytes()); // sync sample
        let traf = mk_box(b"traf", &mk_box(b"tfhd", &tfhd));
        let moof = mk_box(b"moof", &traf);
        let mdat = mk_box(b"mdat", b"hello_frame_data");

        let mut full = Vec::new();
        full.extend_from_slice(&ftyp);
        full.extend_from_slice(&moov);
        full.extend_from_slice(&moof);
        full.extend_from_slice(&mdat);

        let mut demux = Fmp4Demuxer::new();
        let mut init_count = 0;
        let mut frag_count = 0;
        let mut key_count = 0;
        for chunk in full.chunks(5) {
            for ev in demux.push(chunk) {
                match ev {
                    Mp4Event::Init { .. } => init_count += 1,
                    Mp4Event::Fragment(f) => {
                        frag_count += 1;
                        if f.is_keyframe {
                            key_count += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(init_count, 1);
        assert_eq!(frag_count, 1);
        assert_eq!(key_count, 1);
    }
}
