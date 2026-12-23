use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::imageops::FilterType;
use image::{Rgb, RgbImage};
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::Tensor;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tracing::{info, warn};

use crate::models::MotionZone;

const INPUT_SIZE: u32 = 640;

const COCO_CLASSES: [&str; 80] = [
    "person", "bicycle", "car", "motorcycle", "airplane", "bus", "train", "truck", "boat",
    "traffic light", "fire hydrant", "stop sign", "parking meter", "bench", "bird", "cat", "dog",
    "horse", "sheep", "cow", "elephant", "bear", "zebra", "giraffe", "backpack", "umbrella",
    "handbag", "tie", "suitcase", "frisbee", "skis", "snowboard", "sports ball", "kite",
    "baseball bat", "baseball glove", "skateboard", "surfboard", "tennis racket", "bottle",
    "wine glass", "cup", "fork", "knife", "spoon", "bowl", "banana", "apple", "sandwich",
    "orange", "broccoli", "carrot", "hot dog", "pizza", "donut", "cake", "chair", "couch",
    "potted plant", "bed", "dining table", "toilet", "tv", "laptop", "mouse", "remote",
    "keyboard", "cell phone", "microwave", "oven", "toaster", "sink", "refrigerator", "book",
    "clock", "vase", "scissors", "teddy bear", "hair drier", "toothbrush",
];

fn pt_label(class: &str) -> &'static str {
    match class {
        "person" => "Pessoa",
        "bicycle" => "Bicicleta",
        "car" => "Carro",
        "motorcycle" => "Moto",
        "bus" => "Onibus",
        "truck" => "Caminhao",
        "dog" => "Cachorro",
        "cat" => "Gato",
        "bird" => "Passaro",
        _ => "Objeto",
    }
}

fn class_color(class: &str) -> Rgb<u8> {
    match class {
        "person" => Rgb([16, 185, 129]),  // emerald
        "dog" | "cat" | "bird" => Rgb([245, 158, 11]), // amber
        _ => Rgb([34, 211, 238]),         // cyan
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiDetection {
    pub class: String,
    pub label: String,
    pub confidence: f32,
    pub box_coords: [i32; 4],
}

#[derive(Clone)]
pub struct AiDetector {
    model_path: Option<PathBuf>,
    session: Arc<Mutex<Option<Session>>>,
}

impl AiDetector {
    pub fn discover() -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()));

        let mut candidates = vec![PathBuf::from("models/yolov8n.onnx")];
        if let Some(ref d) = exe_dir {
            candidates.insert(0, d.join("models/yolov8n.onnx"));
        }
        let model_path = candidates.into_iter().find(|p| p.is_file());

        Self {
            model_path,
            session: Arc::new(Mutex::new(None)),
        }
    }

    pub fn is_available(&self) -> bool {
        self.model_path.is_some()
    }

    pub async fn detect_jpeg(
        &self,
        jpeg_bytes: &[u8],
        allowed_classes: &[String],
        confidence: f32,
        zone: Option<&MotionZone>,
        exclude_zones: &[MotionZone],
        annotate_path: Option<&Path>,
    ) -> Result<Vec<AiDetection>, String> {
        let model_path = self
            .model_path
            .clone()
            .ok_or_else(|| "models/yolov8n.onnx não encontrado.".to_string())?;

        let jpg_owned = jpeg_bytes.to_vec();
        let classes_owned = allowed_classes.to_vec();
        let zone_owned = zone.cloned();
        let excludes_owned = exclude_zones.to_vec();
        let annotate_owned = annotate_path.map(|p| p.to_path_buf());
        let min_conf = confidence.clamp(0.15, 0.95);
        let session_arc = self.session.clone();

        tokio::task::spawn_blocking(move || {
            let mut guard = session_arc.blocking_lock();
            if guard.is_none() {
                let threads = std::thread::available_parallelism()
                    .map(|n| n.get().clamp(1, 4))
                    .unwrap_or(2);
                let env = ort::init()
                    .build()
                    .map_err(|e| format!("Erro inicializando ONNX Runtime: {e}"))?;
                let mut builder = Session::builder(&env)
                    .map_err(|e| format!("Erro criando sessão ONNX: {e}"))?
                    .with_optimization_level(GraphOptimizationLevel::Level3)
                    .map_err(|e| format!("Erro configurando otimização ONNX: {e}"))?
                    .with_intra_threads(threads)
                    .map_err(|e| format!("Erro configurando threads ONNX: {e}"))?;
                let sess = builder
                    .commit_from_file(&model_path)
                    .map_err(|e| format!("Erro carregando modelo {:?}: {e}", model_path))?;
                info!(model = %model_path.display(), threads, "IA nativa Rust (YOLOv8n ONNX) carregada");
                *guard = Some(sess);
            }
            let session = guard.as_mut().unwrap();
            run_yolov8(
                session,
                &jpg_owned,
                &classes_owned,
                min_conf,
                zone_owned.as_ref(),
                &excludes_owned,
                annotate_owned.as_deref(),
            )
        })
        .await
        .map_err(|e| format!("Erro na thread IA: {e}"))?
        .inspect_err(|e| warn!(error = %e, "AI inference error"))
    }
}

fn letterbox(img: &RgbImage, size: u32) -> (RgbImage, f32, u32, u32) {
    let (w, h) = img.dimensions();
    let scale = (size as f32 / w as f32).min(size as f32 / h as f32);
    let nw = ((w as f32 * scale).round() as u32).clamp(1, size);
    let nh = ((h as f32 * scale).round() as u32).clamp(1, size);
    let resized = image::imageops::resize(img, nw, nh, FilterType::Triangle);

    let pad_x = (size - nw) / 2;
    let pad_y = (size - nh) / 2;
    let mut canvas = RgbImage::from_pixel(size, size, Rgb([114, 114, 114]));
    image::imageops::overlay(&mut canvas, &resized, pad_x as i64, pad_y as i64);
    (canvas, scale, pad_x, pad_y)
}

fn point_in_rect(px: f32, py: f32, z: &MotionZone) -> bool {
    let c = z.clamped();
    px >= c.x && px <= c.x + c.w && py >= c.y && py <= c.y + c.h
}

fn iou(a: &[i32; 4], b: &[i32; 4]) -> f32 {
    let x1 = a[0].max(b[0]) as f32;
    let y1 = a[1].max(b[1]) as f32;
    let x2 = a[2].min(b[2]) as f32;
    let y2 = a[3].min(b[3]) as f32;
    let inter = (x2 - x1).max(0.0) * (y2 - y1).max(0.0);
    if inter <= 0.0 {
        return 0.0;
    }
    let area_a = ((a[2] - a[0]).max(0) * (a[3] - a[1]).max(0)) as f32;
    let area_b = ((b[2] - b[0]).max(0) * (b[3] - b[1]).max(0)) as f32;
    let denom = area_a + area_b - inter;
    if denom > 0.0 { inter / denom } else { 0.0 }
}

fn run_yolov8(
    session: &mut Session,
    jpeg_bytes: &[u8],
    allowed_classes: &[String],
    min_conf: f32,
    roi_zone: Option<&MotionZone>,
    exclude_zones: &[MotionZone],
    annotate_path: Option<&Path>,
) -> Result<Vec<AiDetection>, String> {
    let decoded = image::load_from_memory(jpeg_bytes)
        .map_err(|e| format!("Falha ao decodificar JPEG: {e}"))?
        .to_rgb8();
    let (orig_w, orig_h) = decoded.dimensions();
    if orig_w == 0 || orig_h == 0 {
        return Ok(Vec::new());
    }

    let (lb, scale, pad_x, pad_y) = letterbox(&decoded, INPUT_SIZE);
    let side = INPUT_SIZE as usize;
    let plane = side * side;
    let mut chw = vec![0.0f32; 3 * plane];
    let raw = lb.as_raw();
    for i in 0..plane {
        chw[i] = raw[i * 3] as f32 / 255.0;
        chw[plane + i] = raw[i * 3 + 1] as f32 / 255.0;
        chw[2 * plane + i] = raw[i * 3 + 2] as f32 / 255.0;
    }

    let input = Tensor::<f32>::from_array(([1usize, 3, side, side], chw))
        .map_err(|e| format!("Falha criando tensor de entrada: {e}"))?;
    let outputs = session
        .run(ort::inputs![input])
        .map_err(|e| format!("Erro na inferência ONNX: {e}"))?;
    let (shape, data) = outputs[0]
        .try_extract_tensor::<f32>()
        .map_err(|e| format!("Erro lendo tensor de saída: {e}"))?;

    // YOLOv8 output layout: [1, 84, 8400]
    let dims: Vec<usize> = shape.iter().map(|&d| d as usize).collect();
    if dims.len() != 3 || dims[1] < 5 || dims[2] == 0 {
        return Err(format!("Formato de saída YOLOv8 inesperado: {:?}", dims));
    }
    let num_attrs = dims[1];
    let num_preds = dims[2];
    let num_classes = (num_attrs - 4).min(COCO_CLASSES.len());

    let mut candidates: Vec<AiDetection> = Vec::new();

    for i in 0..num_preds {
        let mut best_cls = 0usize;
        let mut best_score = 0.0f32;
        for c in 0..num_classes {
            let s = data[(4 + c) * num_preds + i];
            if s > best_score {
                best_score = s;
                best_cls = c;
            }
        }
        if best_score < min_conf {
            continue;
        }
        let cname = COCO_CLASSES[best_cls];
        if !allowed_classes.iter().any(|a| a == cname) {
            continue;
        }

        let cx = data[i];
        let cy = data[num_preds + i];
        let bw = data[2 * num_preds + i];
        let bh = data[3 * num_preds + i];

        let x1 = ((cx - bw * 0.5 - pad_x as f32) / scale).clamp(0.0, orig_w as f32);
        let y1 = ((cy - bh * 0.5 - pad_y as f32) / scale).clamp(0.0, orig_h as f32);
        let x2 = ((cx + bw * 0.5 - pad_x as f32) / scale).clamp(0.0, orig_w as f32);
        let y2 = ((cy + bh * 0.5 - pad_y as f32) / scale).clamp(0.0, orig_h as f32);
        if x2 <= x1 || y2 <= y1 {
            continue;
        }

        let nx = ((x1 + x2) * 0.5) / orig_w as f32;
        let ny = ((y1 + y2) * 0.5) / orig_h as f32;
        if let Some(roi) = roi_zone {
            if !point_in_rect(nx, ny, roi) {
                continue;
            }
        }
        if exclude_zones.iter().any(|ez| point_in_rect(nx, ny, ez)) {
            continue;
        }

        candidates.push(AiDetection {
            class: cname.to_string(),
            label: pt_label(cname).to_string(),
            confidence: (best_score * 1000.0).round() / 1000.0,
            box_coords: [x1 as i32, y1 as i32, x2 as i32, y2 as i32],
        });
    }

    // Class-aware NMS
    candidates.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    let mut kept: Vec<AiDetection> = Vec::new();
    for cand in candidates {
        let suppressed = kept
            .iter()
            .any(|k| k.class == cand.class && iou(&k.box_coords, &cand.box_coords) > 0.45);
        if !suppressed {
            kept.push(cand);
        }
    }

    if let Some(out_path) = annotate_path {
        if !kept.is_empty() {
            let mut canvas = decoded;
            for det in &kept {
                let col = class_color(&det.class);
                draw_box_rect(&mut canvas, det.box_coords, col);
                let tag = format!("{} {}%", det.label, (det.confidence * 100.0).round() as i32);
                draw_label(&mut canvas, det.box_coords[0], det.box_coords[1], &tag, col);
            }
            let _ = canvas.save(out_path);
        }
    }

    Ok(kept)
}

fn draw_box_rect(img: &mut RgbImage, b: [i32; 4], color: Rgb<u8>) {
    let (w, h) = img.dimensions();
    let x1 = b[0].clamp(0, w.saturating_sub(1) as i32) as u32;
    let y1 = b[1].clamp(0, h.saturating_sub(1) as i32) as u32;
    let x2 = b[2].clamp(0, w.saturating_sub(1) as i32) as u32;
    let y2 = b[3].clamp(0, h.saturating_sub(1) as i32) as u32;

    for t in 0..2u32 {
        for x in x1..=x2 {
            if y1 + t < h {
                img.put_pixel(x, y1 + t, color);
            }
            if y2 >= t {
                img.put_pixel(x, y2 - t, color);
            }
        }
        for y in y1..=y2 {
            if x1 + t < w {
                img.put_pixel(x1 + t, y, color);
            }
            if x2 >= t {
                img.put_pixel(x2 - t, y, color);
            }
        }
    }
}

fn draw_label(img: &mut RgbImage, x: i32, y: i32, text: &str, bg: Rgb<u8>) {
    let (w, h) = img.dimensions();
    let text_w = (text.len() as u32) * 6 + 6;
    let text_h = 11u32;
    let bx = x.clamp(0, w.saturating_sub(text_w) as i32) as u32;
    let by = (y - text_h as i32).max(0) as u32;

    for py in by..(by + text_h).min(h) {
        for px in bx..(bx + text_w).min(w) {
            img.put_pixel(px, py, bg);
        }
    }

    let fg = Rgb([10, 14, 18]);
    let mut cx = bx + 3;
    for ch in text.chars() {
        let glyph = glyph_5x7(ch.to_ascii_uppercase());
        for (ry, row) in glyph.iter().enumerate() {
            for rx in 0..5u32 {
                if (row >> (4 - rx)) & 1 == 1 {
                    let px = cx + rx;
                    let py = by + 2 + ry as u32;
                    if px < w && py < h {
                        img.put_pixel(px, py, fg);
                    }
                }
            }
        }
        cx += 6;
    }
}

/// Compact built-in 5x7 ASCII font so snapshot labels work with zero external font files.
fn glyph_5x7(c: char) -> [u8; 7] {
    match c {
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        '%' => [0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011],
        _ => [0; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_yolov8_loads_and_detects_if_model_present() {
        let model = PathBuf::from("models/yolov8n.onnx");
        if !model.is_file() {
            return;
        }
        let img = RgbImage::from_pixel(320, 240, Rgb([0, 0, 0]));
        let mut jpg = std::io::Cursor::new(Vec::new());
        img.write_to(&mut jpg, image::ImageFormat::Jpeg).unwrap();
        let env = ort::init().build().unwrap();
        let mut sess = Session::builder(&env)
            .unwrap()
            .with_intra_threads(2)
            .unwrap()
            .commit_from_file(&model)
            .unwrap();
        let res = run_yolov8(
            &mut sess,
            jpg.get_ref(),
            &["person".to_string(), "car".to_string()],
            0.35,
            None,
            &[],
            None,
        )
        .unwrap();
        assert!(res.is_empty());
    }
}
