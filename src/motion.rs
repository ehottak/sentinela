use crate::models::{MotionConfig, MotionZone};

pub const MOTION_WIDTH: usize = 160;
pub const MOTION_HEIGHT: usize = 90;
pub const MOTION_FRAME_BYTES: usize = MOTION_WIDTH * MOTION_HEIGHT;

#[derive(Debug, Clone, Copy)]
pub struct MotionResult {
    pub triggered: bool,
    pub score: f32,
    pub area_percent: f32,
}

pub struct MotionDetector {
    width: usize,
    height: usize,
    background: Option<Vec<f32>>,
    warmup_frames: usize,
    consecutive_hits: u8,
}

pub fn parse_hhmm(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    let hh: u32 = h.parse().ok()?;
    let mm: u32 = m.parse().ok()?;
    if hh < 24 && mm < 60 {
        Some(hh * 60 + mm)
    } else {
        None
    }
}

pub fn is_within_schedule(cfg: &MotionConfig, hour: u32, minute: u32) -> bool {
    if !cfg.schedule_enabled {
        return true;
    }
    let (Some(start), Some(end)) = (parse_hhmm(&cfg.schedule_start), parse_hhmm(&cfg.schedule_end))
    else {
        return true;
    };
    let now = hour * 60 + minute;
    if start <= end {
        now >= start && now <= end
    } else {
        // Overnight range (e.g. 22:00 -> 06:00)
        now >= start || now <= end
    }
}

fn in_zone(x: usize, y: usize, w: usize, h: usize, z: &MotionZone) -> bool {
    let c = z.clamped();
    let nx = x as f32 / w as f32;
    let ny = y as f32 / h as f32;
    nx >= c.x && nx <= c.x + c.w && ny >= c.y && ny <= c.y + c.h
}

impl MotionDetector {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            background: None,
            warmup_frames: 0,
            consecutive_hits: 0,
        }
    }

    pub fn analyze(&mut self, frame: &[u8], cfg: &MotionConfig) -> MotionResult {
        let expected = self.width * self.height;
        if frame.len() != expected {
            return MotionResult {
                triggered: false,
                score: 0.0,
                area_percent: 0.0,
            };
        }

        let Some(ref mut bg) = self.background else {
            self.background = Some(frame.iter().map(|&p| p as f32).collect());
            self.warmup_frames = 1;
            return MotionResult {
                triggered: false,
                score: 0.0,
                area_percent: 0.0,
            };
        };

        // Determine active pixel indices (inside optional ROI and outside all exclude_zones)
        let mut mean_shift: f32 = 0.0;
        let mut active_count: usize = 0;

        for y in 0..self.height {
            let row = y * self.width;
            for x in 0..self.width {
                if let Some(ref roi) = cfg.zone {
                    if !in_zone(x, y, self.width, self.height, roi) {
                        continue;
                    }
                }
                if cfg
                    .exclude_zones
                    .iter()
                    .any(|ez| in_zone(x, y, self.width, self.height, ez))
                {
                    continue;
                }
                let idx = row + x;
                mean_shift += frame[idx] as f32 - bg[idx];
                active_count += 1;
            }
        }

        // Global lighting-shift compensation (clouds, auto-exposure, smooth sunlight changes)
        if active_count > 0 {
            mean_shift /= active_count as f32;
        }
        // Only compensate mild global drift (< 28 luma levels); huge shifts still get caught by max_area_percent
        let shift_comp = mean_shift.clamp(-24.0, 24.0);

        let sens = cfg.sensitivity.clamp(1, 100) as f32;
        let pixel_thresh = (55.0 - sens * 0.46).clamp(8.0, 54.0);
        let alpha = if self.warmup_frames < 4 { 0.45 } else { 0.08 };

        let mut changed_pixels: usize = 0;
        let mut diff_sum: f32 = 0.0;

        for y in 0..self.height {
            let row = y * self.width;
            for x in 0..self.width {
                if let Some(ref roi) = cfg.zone {
                    if !in_zone(x, y, self.width, self.height, roi) {
                        continue;
                    }
                }
                if cfg
                    .exclude_zones
                    .iter()
                    .any(|ez| in_zone(x, y, self.width, self.height, ez))
                {
                    continue;
                }
                let idx = row + x;
                let curr = frame[idx] as f32;
                let diff = (curr - bg[idx] - shift_comp).abs();
                diff_sum += diff;
                if diff >= pixel_thresh {
                    changed_pixels += 1;
                }
            }
        }

        // Adapt entire background smoothly with EMA
        for i in 0..expected {
            let curr = frame[i] as f32;
            bg[i] = bg[i] * (1.0 - alpha) + curr * alpha;
        }

        self.warmup_frames = self.warmup_frames.saturating_add(1);
        if self.warmup_frames <= 3 || active_count == 0 {
            self.consecutive_hits = 0;
            return MotionResult {
                triggered: false,
                score: 0.0,
                area_percent: 0.0,
            };
        }

        let area_percent = (changed_pixels as f32 / active_count as f32) * 100.0;
        let mean_diff = diff_sum / active_count as f32;
        let score = (mean_diff * 2.0 + area_percent).min(100.0);

        let min_a = cfg.min_area_percent.max(0.1);
        let max_a = cfg.max_area_percent.clamp(min_a + 1.0, 100.0);
        let raw_hit = cfg.enabled && area_percent >= min_a && area_percent <= max_a;

        if raw_hit {
            self.consecutive_hits = self.consecutive_hits.saturating_add(1);
        } else {
            self.consecutive_hits = 0;
        }

        let required = cfg.min_consecutive_frames.clamp(1, 8);
        let triggered = raw_hit && self.consecutive_hits >= required;

        MotionResult {
            triggered,
            score,
            area_percent,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_scene_does_not_trigger_motion() {
        let mut det = MotionDetector::new(16, 16);
        let cfg = MotionConfig::default();
        let frame = vec![100u8; 256];
        for _ in 0..10 {
            assert!(!det.analyze(&frame, &cfg).triggered);
        }
    }

    #[test]
    fn block_change_respects_consecutive_frames_and_exclude_zone() {
        let mut det = MotionDetector::new(16, 16);
        let mut cfg = MotionConfig::default();
        cfg.sensitivity = 80;
        cfg.min_area_percent = 5.0;
        cfg.min_consecutive_frames = 2;

        let bg = vec![60u8; 256];
        for _ in 0..5 {
            det.analyze(&bg, &cfg);
        }

        let mut moved = bg.clone();
        for y in 10..15 {
            for x in 10..15 {
                moved[y * 16 + x] = 220;
            }
        }
        // First frame alone does not trigger when min_consecutive_frames=2
        assert!(!det.analyze(&moved, &cfg).triggered);
        // Second consecutive frame triggers
        assert!(det.analyze(&moved, &cfg).triggered);

        // Exclusion mask over bottom-right suppresses it completely
        let mut det2 = MotionDetector::new(16, 16);
        let mut ex_cfg = cfg.clone();
        ex_cfg.exclude_zones = vec![MotionZone {
            x: 0.5,
            y: 0.5,
            w: 0.5,
            h: 0.5,
        }];
        for _ in 0..5 {
            det2.analyze(&bg, &ex_cfg);
        }
        assert!(!det2.analyze(&moved, &ex_cfg).triggered);
        assert!(!det2.analyze(&moved, &ex_cfg).triggered);
    }

    #[test]
    fn global_flash_and_mild_lighting_shift_are_ignored() {
        let mut det = MotionDetector::new(16, 16);
        let mut cfg = MotionConfig::default();
        cfg.sensitivity = 70;
        cfg.min_consecutive_frames = 1;
        cfg.max_area_percent = 65.0;

        let bg = vec![60u8; 256];
        for _ in 0..5 {
            det.analyze(&bg, &cfg);
        }
        // Mild uniform lighting shift (+18 across whole image)
        let cloud = vec![78u8; 256];
        assert!(!det.analyze(&cloud, &cfg).triggered);

        // Huge IR switch / headlight flash (100% changed)
        let flash = vec![240u8; 256];
        assert!(!det.analyze(&flash, &cfg).triggered);
    }

    #[test]
    fn schedule_handles_overnight_windows() {
        let mut cfg = MotionConfig::default();
        cfg.schedule_enabled = true;
        cfg.schedule_start = "22:00".to_string();
        cfg.schedule_end = "06:00".to_string();
        assert!(is_within_schedule(&cfg, 23, 30));
        assert!(is_within_schedule(&cfg, 3, 15));
        assert!(!is_within_schedule(&cfg, 12, 0));
    }
}
