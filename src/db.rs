use std::path::Path;
use std::sync::{Arc, Mutex};

use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};

use crate::models::{
    AppSettings, Camera, CameraProtocol, MotionConfig, MotionEvent, PtzPreset, RecordingEntry,
    RecordingMode, RtspTransport,
};

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;
            PRAGMA busy_timeout = 5000;

            CREATE TABLE IF NOT EXISTS cameras (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                protocol TEXT NOT NULL,
                host TEXT NOT NULL DEFAULT '',
                port INTEGER NOT NULL DEFAULT 554,
                username TEXT NOT NULL DEFAULT '',
                password TEXT NOT NULL DEFAULT '',
                channel INTEGER NOT NULL DEFAULT 1,
                rtsp_url TEXT NOT NULL DEFAULT '',
                substream_url TEXT NOT NULL DEFAULT '',
                onvif_xaddr TEXT NOT NULL DEFAULT '',
                onvif_profile_token TEXT NOT NULL DEFAULT '',
                p2p_cloud_id TEXT NOT NULL DEFAULT '',
                rtsp_transport TEXT NOT NULL DEFAULT 'tcp',
                audio_enabled INTEGER NOT NULL DEFAULT 1,
                record_mode TEXT NOT NULL DEFAULT 'motion',
                segment_secs INTEGER NOT NULL DEFAULT 60,
                ptz_enabled INTEGER NOT NULL DEFAULT 0,
                motion_json TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                sort_order INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS recordings (
                id TEXT PRIMARY KEY,
                camera_id TEXT NOT NULL,
                camera_name TEXT NOT NULL,
                file_path TEXT NOT NULL,
                filename TEXT NOT NULL,
                started_at TEXT NOT NULL,
                ended_at TEXT,
                duration_secs REAL NOT NULL DEFAULT 0,
                size_bytes INTEGER NOT NULL DEFAULT 0,
                trigger TEXT NOT NULL DEFAULT 'continuous',
                status TEXT NOT NULL DEFAULT 'recording',
                FOREIGN KEY(camera_id) REFERENCES cameras(id) ON DELETE CASCADE
            );
            CREATE INDEX IF NOT EXISTS idx_recordings_started ON recordings(started_at DESC);
            CREATE INDEX IF NOT EXISTS idx_recordings_cam ON recordings(camera_id, started_at DESC);

            CREATE TABLE IF NOT EXISTS events (
                id TEXT PRIMARY KEY,
                camera_id TEXT NOT NULL,
                camera_name TEXT NOT NULL,
                detected_at TEXT NOT NULL,
                score REAL NOT NULL DEFAULT 0,
                area_percent REAL NOT NULL DEFAULT 0,
                snapshot_file TEXT,
                recording_id TEXT,
                labels_json TEXT NOT NULL DEFAULT '[]',
                FOREIGN KEY(camera_id) REFERENCES cameras(id) ON DELETE CASCADE
            );
            CREATE INDEX IF NOT EXISTS idx_events_detected ON events(detected_at DESC);

            CREATE TABLE IF NOT EXISTS ptz_presets (
                camera_id TEXT NOT NULL,
                token TEXT NOT NULL,
                name TEXT NOT NULL,
                pan REAL NOT NULL DEFAULT 0,
                tilt REAL NOT NULL DEFAULT 0,
                zoom REAL NOT NULL DEFAULT 1,
                PRIMARY KEY (camera_id, token),
                FOREIGN KEY(camera_id) REFERENCES cameras(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            ",
        )?;

        // Safe migration for existing DBs created before AI labels support
        let _ = conn.execute(
            "ALTER TABLE events ADD COLUMN labels_json TEXT NOT NULL DEFAULT '[]'",
            [],
        );

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub fn list_cameras(&self) -> rusqlite::Result<Vec<Camera>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, name, protocol, host, port, username, password, channel,
                    rtsp_url, substream_url, onvif_xaddr, onvif_profile_token, p2p_cloud_id,
                    rtsp_transport, audio_enabled, record_mode, segment_secs, ptz_enabled,
                    motion_json, enabled, sort_order, created_at
             FROM cameras
             ORDER BY sort_order ASC, created_at ASC",
        )?;

        let rows = stmt.query_map([], row_to_camera)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_camera(&self, id: &str) -> rusqlite::Result<Option<Camera>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, name, protocol, host, port, username, password, channel,
                    rtsp_url, substream_url, onvif_xaddr, onvif_profile_token, p2p_cloud_id,
                    rtsp_transport, audio_enabled, record_mode, segment_secs, ptz_enabled,
                    motion_json, enabled, sort_order, created_at
             FROM cameras WHERE id = ?1",
            params![id],
            row_to_camera,
        )
        .optional()
    }

    pub fn upsert_camera(&self, cam: &Camera) -> rusqlite::Result<()> {
        let motion_json =
            serde_json::to_string(&cam.motion).unwrap_or_else(|_| "{}".to_string());
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO cameras (
                id, name, protocol, host, port, username, password, channel,
                rtsp_url, substream_url, onvif_xaddr, onvif_profile_token, p2p_cloud_id,
                rtsp_transport, audio_enabled, record_mode, segment_secs, ptz_enabled,
                motion_json, enabled, sort_order, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                protocol = excluded.protocol,
                host = excluded.host,
                port = excluded.port,
                username = excluded.username,
                password = excluded.password,
                channel = excluded.channel,
                rtsp_url = excluded.rtsp_url,
                substream_url = excluded.substream_url,
                onvif_xaddr = excluded.onvif_xaddr,
                onvif_profile_token = excluded.onvif_profile_token,
                p2p_cloud_id = excluded.p2p_cloud_id,
                rtsp_transport = excluded.rtsp_transport,
                audio_enabled = excluded.audio_enabled,
                record_mode = excluded.record_mode,
                segment_secs = excluded.segment_secs,
                ptz_enabled = excluded.ptz_enabled,
                motion_json = excluded.motion_json,
                enabled = excluded.enabled,
                sort_order = excluded.sort_order",
            params![
                cam.id,
                cam.name,
                cam.protocol.as_str(),
                cam.host,
                cam.port,
                cam.username,
                cam.password,
                cam.channel,
                cam.rtsp_url,
                cam.substream_url,
                cam.onvif_xaddr,
                cam.onvif_profile_token,
                cam.p2p_cloud_id,
                cam.rtsp_transport.as_str(),
                cam.audio_enabled as i32,
                cam.record_mode.as_str(),
                cam.segment_secs,
                cam.ptz_enabled as i32,
                motion_json,
                cam.enabled as i32,
                cam.sort_order,
                cam.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn delete_camera(&self, id: &str) -> rusqlite::Result<bool> {
        let conn = self.conn.lock().unwrap();
        let affected = conn.execute("DELETE FROM cameras WHERE id = ?1", params![id])?;
        Ok(affected > 0)
    }

    pub fn mark_stale_recordings_interrupted(&self) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE recordings SET status = 'ready', ended_at = COALESCE(ended_at, ?1) WHERE status = 'recording'",
            params![Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn insert_recording(&self, rec: &RecordingEntry) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO recordings (
                id, camera_id, camera_name, file_path, filename,
                started_at, ended_at, duration_secs, size_bytes, trigger, status
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                rec.id,
                rec.camera_id,
                rec.camera_name,
                rec.file_path,
                rec.filename,
                rec.started_at,
                rec.ended_at,
                rec.duration_secs,
                rec.size_bytes as i64,
                rec.trigger,
                rec.status,
            ],
        )?;
        Ok(())
    }

    pub fn finalize_recording(
        &self,
        id: &str,
        ended_at: &str,
        duration_secs: f64,
        size_bytes: u64,
        status: &str,
    ) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE recordings SET ended_at = ?2, duration_secs = ?3, size_bytes = ?4, status = ?5 WHERE id = ?1",
            params![id, ended_at, duration_secs, size_bytes as i64, status],
        )?;
        Ok(())
    }

    pub fn list_recordings(
        &self,
        camera_id: Option<&str>,
        limit: usize,
    ) -> rusqlite::Result<Vec<RecordingEntry>> {
        let conn = self.conn.lock().unwrap();
        let mut out = Vec::new();
        if let Some(cid) = camera_id {
            let mut stmt = conn.prepare(
                "SELECT id, camera_id, camera_name, file_path, filename, started_at, ended_at,
                        duration_secs, size_bytes, trigger, status
                 FROM recordings WHERE camera_id = ?1
                 ORDER BY started_at DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![cid, limit as i64], row_to_recording)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, camera_id, camera_name, file_path, filename, started_at, ended_at,
                        duration_secs, size_bytes, trigger, status
                 FROM recordings
                 ORDER BY started_at DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit as i64], row_to_recording)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    pub fn list_recordings_oldest_first(&self) -> rusqlite::Result<Vec<RecordingEntry>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, camera_id, camera_name, file_path, filename, started_at, ended_at,
                    duration_secs, size_bytes, trigger, status
             FROM recordings
             WHERE status != 'recording'
             ORDER BY started_at ASC",
        )?;
        let rows = stmt.query_map([], row_to_recording)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_recording(&self, id: &str) -> rusqlite::Result<Option<RecordingEntry>> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT id, camera_id, camera_name, file_path, filename, started_at, ended_at,
                    duration_secs, size_bytes, trigger, status
             FROM recordings WHERE id = ?1",
            params![id],
            row_to_recording,
        )
        .optional()
    }

    pub fn delete_recording(
        &self,
        id: &str,
    ) -> rusqlite::Result<Option<(RecordingEntry, Vec<String>)>> {
        let existing = self.get_recording(id)?;
        if let Some(entry) = existing {
            let conn = self.conn.lock().unwrap();
            let snaps = collect_and_delete_events_for_recording(&conn, id)?;
            conn.execute("DELETE FROM recordings WHERE id = ?1", params![id])?;
            Ok(Some((entry, snaps)))
        } else {
            Ok(None)
        }
    }

    pub fn delete_recordings_bulk(
        &self,
        ids: &[String],
    ) -> rusqlite::Result<Vec<(RecordingEntry, Vec<String>)>> {
        let mut removed = Vec::new();
        for id in ids {
            if let Some(pair) = self.delete_recording(id)? {
                removed.push(pair);
            }
        }
        Ok(removed)
    }

    pub fn delete_event(&self, id: &str) -> rusqlite::Result<Option<String>> {
        let conn = self.conn.lock().unwrap();
        let snap: Option<Option<String>> = conn
            .query_row(
                "SELECT snapshot_file FROM events WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(snapshot_file) = snap {
            conn.execute("DELETE FROM events WHERE id = ?1", params![id])?;
            Ok(Some(snapshot_file.unwrap_or_default()))
        } else {
            Ok(None)
        }
    }

    pub fn delete_events_bulk(&self, ids: &[String]) -> rusqlite::Result<(usize, Vec<String>)> {
        let mut deleted = 0usize;
        let mut snaps = Vec::new();
        for id in ids {
            if let Some(s) = self.delete_event(id)? {
                deleted += 1;
                if !s.is_empty() {
                    snaps.push(s);
                }
            }
        }
        Ok((deleted, snaps))
    }

    pub fn clear_events(&self, camera_id: Option<&str>) -> rusqlite::Result<(usize, Vec<String>)> {
        let conn = self.conn.lock().unwrap();
        let mut snaps = Vec::new();
        let deleted = if let Some(cid) = camera_id {
            let mut stmt = conn.prepare(
                "SELECT snapshot_file FROM events WHERE camera_id = ?1 AND snapshot_file IS NOT NULL",
            )?;
            let rows = stmt.query_map(params![cid], |r| r.get::<_, String>(0))?;
            for r in rows {
                snaps.push(r?);
            }
            drop(stmt);
            conn.execute("DELETE FROM events WHERE camera_id = ?1", params![cid])?
        } else {
            let mut stmt =
                conn.prepare("SELECT snapshot_file FROM events WHERE snapshot_file IS NOT NULL")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            for r in rows {
                snaps.push(r?);
            }
            drop(stmt);
            conn.execute("DELETE FROM events", [])?
        };
        Ok((deleted, snaps))
    }

    pub fn prune_orphaned_events(&self) -> rusqlite::Result<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT snapshot_file FROM events
             WHERE recording_id IS NOT NULL
               AND recording_id NOT IN (SELECT id FROM recordings)
               AND snapshot_file IS NOT NULL",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut snaps = Vec::new();
        for r in rows {
            snaps.push(r?);
        }
        drop(stmt);
        conn.execute(
            "DELETE FROM events
             WHERE recording_id IS NOT NULL
               AND recording_id NOT IN (SELECT id FROM recordings)",
            [],
        )?;
        Ok(snaps)
    }

    pub fn storage_summary(&self) -> rusqlite::Result<(u64, usize, usize)> {
        let conn = self.conn.lock().unwrap();
        let (bytes, count): (i64, i64) = conn.query_row(
            "SELECT COALESCE(SUM(size_bytes), 0), COUNT(*) FROM recordings",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let events: i64 =
            conn.query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))?;
        Ok((bytes.max(0) as u64, count.max(0) as usize, events.max(0) as usize))
    }

    pub fn insert_event(&self, ev: &MotionEvent) -> rusqlite::Result<()> {
        let labels_json = serde_json::to_string(&ev.labels).unwrap_or_else(|_| "[]".to_string());
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO events (id, camera_id, camera_name, detected_at, score, area_percent, snapshot_file, recording_id, labels_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                ev.id,
                ev.camera_id,
                ev.camera_name,
                ev.detected_at,
                ev.score,
                ev.area_percent,
                ev.snapshot_file,
                ev.recording_id,
                labels_json,
            ],
        )?;
        Ok(())
    }

    pub fn attach_event_recording(&self, event_id: &str, recording_id: &str) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE events SET recording_id = ?2 WHERE id = ?1",
            params![event_id, recording_id],
        )?;
        Ok(())
    }

    pub fn list_events(
        &self,
        camera_id: Option<&str>,
        limit: usize,
    ) -> rusqlite::Result<Vec<MotionEvent>> {
        let conn = self.conn.lock().unwrap();
        let mut out = Vec::new();
        if let Some(cid) = camera_id {
            let mut stmt = conn.prepare(
                "SELECT id, camera_id, camera_name, detected_at, score, area_percent, snapshot_file, recording_id, labels_json
                 FROM events WHERE camera_id = ?1
                 ORDER BY detected_at DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![cid, limit as i64], row_to_event)?;
            for r in rows {
                out.push(r?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, camera_id, camera_name, detected_at, score, area_percent, snapshot_file, recording_id, labels_json
                 FROM events
                 ORDER BY detected_at DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit as i64], row_to_event)?;
            for r in rows {
                out.push(r?);
            }
        }
        Ok(out)
    }

    pub fn prune_old_events(&self, cutoff_iso: &str) -> rusqlite::Result<Vec<String>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT snapshot_file FROM events WHERE detected_at < ?1 AND snapshot_file IS NOT NULL",
        )?;
        let rows = stmt.query_map(params![cutoff_iso], |r| r.get::<_, String>(0))?;
        let mut files = Vec::new();
        for r in rows {
            files.push(r?);
        }
        drop(stmt);
        conn.execute("DELETE FROM events WHERE detected_at < ?1", params![cutoff_iso])?;
        Ok(files)
    }

    pub fn list_local_presets(&self, camera_id: &str) -> rusqlite::Result<Vec<(PtzPreset, f32, f32, f32)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT token, name, pan, tilt, zoom FROM ptz_presets WHERE camera_id = ?1 ORDER BY token ASC",
        )?;
        let rows = stmt.query_map(params![camera_id], |r| {
            Ok((
                PtzPreset {
                    token: r.get(0)?,
                    name: r.get(1)?,
                },
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn save_local_preset(
        &self,
        camera_id: &str,
        token: &str,
        name: &str,
        pan: f32,
        tilt: f32,
        zoom: f32,
    ) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO ptz_presets (camera_id, token, name, pan, tilt, zoom)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(camera_id, token) DO UPDATE SET
                name = excluded.name, pan = excluded.pan, tilt = excluded.tilt, zoom = excluded.zoom",
            params![camera_id, token, name, pan, tilt, zoom],
        )?;
        Ok(())
    }

    pub fn delete_local_preset(&self, camera_id: &str, token: &str) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "DELETE FROM ptz_presets WHERE camera_id = ?1 AND token = ?2",
            params![camera_id, token],
        )?;
        Ok(())
    }

    pub fn get_settings(&self) -> rusqlite::Result<AppSettings> {
        let conn = self.conn.lock().unwrap();
        let val: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'app_settings'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(json) = val {
            if let Ok(parsed) = serde_json::from_str::<AppSettings>(&json) {
                return Ok(parsed);
            }
        }
        Ok(AppSettings::default())
    }

    pub fn save_settings(&self, settings: &AppSettings) -> rusqlite::Result<()> {
        let json = serde_json::to_string(settings).unwrap_or_else(|_| "{}".to_string());
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('app_settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![json],
        )?;
        Ok(())
    }
}

fn row_to_camera(r: &rusqlite::Row<'_>) -> rusqlite::Result<Camera> {
    let protocol_s: String = r.get(2)?;
    let transport_s: String = r.get(13)?;
    let mode_s: String = r.get(15)?;
    let motion_json: String = r.get(18)?;
    let motion: MotionConfig = serde_json::from_str(&motion_json).unwrap_or_default();

    Ok(Camera {
        id: r.get(0)?,
        name: r.get(1)?,
        protocol: CameraProtocol::parse(&protocol_s),
        host: r.get(3)?,
        port: r.get::<_, i64>(4)? as u16,
        username: r.get(5)?,
        password: r.get(6)?,
        channel: r.get::<_, i64>(7)? as u16,
        rtsp_url: r.get(8)?,
        substream_url: r.get(9)?,
        onvif_xaddr: r.get(10)?,
        onvif_profile_token: r.get(11)?,
        p2p_cloud_id: r.get(12)?,
        rtsp_transport: RtspTransport::parse(&transport_s),
        audio_enabled: r.get::<_, i64>(14)? != 0,
        record_mode: RecordingMode::parse(&mode_s),
        segment_secs: r.get::<_, i64>(16)?.max(10) as u64,
        ptz_enabled: r.get::<_, i64>(17)? != 0,
        motion,
        enabled: r.get::<_, i64>(19)? != 0,
        sort_order: r.get(20)?,
        created_at: r.get(21)?,
    })
}

fn row_to_recording(r: &rusqlite::Row<'_>) -> rusqlite::Result<RecordingEntry> {
    Ok(RecordingEntry {
        id: r.get(0)?,
        camera_id: r.get(1)?,
        camera_name: r.get(2)?,
        file_path: r.get(3)?,
        filename: r.get(4)?,
        started_at: r.get(5)?,
        ended_at: r.get(6)?,
        duration_secs: r.get(7)?,
        size_bytes: r.get::<_, i64>(8)?.max(0) as u64,
        trigger: r.get(9)?,
        status: r.get(10)?,
    })
}

fn collect_and_delete_events_for_recording(
    conn: &Connection,
    recording_id: &str,
) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT snapshot_file FROM events WHERE recording_id = ?1 AND snapshot_file IS NOT NULL",
    )?;
    let rows = stmt.query_map(params![recording_id], |r| r.get::<_, String>(0))?;
    let mut snaps = Vec::new();
    for r in rows {
        snaps.push(r?);
    }
    drop(stmt);
    conn.execute(
        "DELETE FROM events WHERE recording_id = ?1",
        params![recording_id],
    )?;
    Ok(snaps)
}

fn row_to_event(r: &rusqlite::Row<'_>) -> rusqlite::Result<MotionEvent> {
    let labels_json: String = r.get(8).unwrap_or_else(|_| "[]".to_string());
    let labels: Vec<String> = serde_json::from_str(&labels_json).unwrap_or_default();
    Ok(MotionEvent {
        id: r.get(0)?,
        camera_id: r.get(1)?,
        camera_name: r.get(2)?,
        detected_at: r.get(3)?,
        score: r.get(4)?,
        area_percent: r.get(5)?,
        snapshot_file: r.get(6)?,
        recording_id: r.get(7)?,
        labels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Camera, MotionConfig};

    fn seed_camera(db: &Database, id: &str) {
        let cam = Camera {
            id: id.to_string(),
            name: "Cam Test".to_string(),
            protocol: CameraProtocol::Rtsp,
            host: "127.0.0.1".to_string(),
            port: 554,
            username: String::new(),
            password: String::new(),
            channel: 1,
            rtsp_url: String::new(),
            substream_url: String::new(),
            onvif_xaddr: String::new(),
            onvif_profile_token: String::new(),
            p2p_cloud_id: String::new(),
            rtsp_transport: RtspTransport::Tcp,
            audio_enabled: false,
            record_mode: RecordingMode::Motion,
            segment_secs: 60,
            ptz_enabled: false,
            motion: MotionConfig::default(),
            enabled: true,
            sort_order: 0,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        };
        db.upsert_camera(&cam).unwrap();
    }

    fn seed_recording(db: &Database, id: &str, cam_id: &str) {
        let rec = RecordingEntry {
            id: id.to_string(),
            camera_id: cam_id.to_string(),
            camera_name: "Cam Test".to_string(),
            file_path: format!("{id}.mp4"),
            filename: format!("{id}.mp4"),
            started_at: "2026-01-01T00:00:00Z".to_string(),
            ended_at: Some("2026-01-01T00:01:00Z".to_string()),
            duration_secs: 60.0,
            size_bytes: 1000,
            trigger: "motion".to_string(),
            status: "ready".to_string(),
        };
        db.insert_recording(&rec).unwrap();
    }

    fn seed_event(db: &Database, id: &str, cam_id: &str, rec_id: Option<&str>, snap: Option<&str>) {
        let ev = MotionEvent {
            id: id.to_string(),
            camera_id: cam_id.to_string(),
            camera_name: "Cam Test".to_string(),
            detected_at: "2026-01-01T00:00:05Z".to_string(),
            score: 50.0,
            area_percent: 5.0,
            snapshot_file: snap.map(|s| s.to_string()),
            recording_id: rec_id.map(|s| s.to_string()),
            labels: Vec::new(),
        };
        db.insert_event(&ev).unwrap();
    }

    #[test]
    fn delete_recording_cascades_linked_events_and_returns_snapshots() {
        let db = Database::open(Path::new(":memory:")).unwrap();
        seed_camera(&db, "c1");
        seed_recording(&db, "r1", "c1");
        seed_recording(&db, "r2", "c1");
        seed_event(&db, "e1", "c1", Some("r1"), Some("e1.jpg"));
        seed_event(&db, "e2", "c1", Some("r2"), Some("e2.jpg"));

        let (_, snaps) = db.delete_recording("r1").unwrap().unwrap();
        assert_eq!(snaps, vec!["e1.jpg".to_string()]);
        let remaining = db.list_events(None, 20).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "e2");
    }

    #[test]
    fn prune_orphaned_events_keeps_live_and_unlinked_events() {
        let db = Database::open(Path::new(":memory:")).unwrap();
        seed_camera(&db, "c1");
        seed_recording(&db, "r_live", "c1");
        seed_event(&db, "e_orphan", "c1", Some("r_deleted"), Some("orphan.jpg"));
        seed_event(&db, "e_live", "c1", Some("r_live"), Some("live.jpg"));
        seed_event(&db, "e_pending", "c1", None, Some("pending.jpg"));

        let snaps = db.prune_orphaned_events().unwrap();
        assert_eq!(snaps, vec!["orphan.jpg".to_string()]);
        let ids: Vec<String> = db
            .list_events(None, 20)
            .unwrap()
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert!(!ids.contains(&"e_orphan".to_string()));
        assert!(ids.contains(&"e_live".to_string()));
        assert!(ids.contains(&"e_pending".to_string()));
    }
}
