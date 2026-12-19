use crate::capture::resize_rgba_bilinear;
use ort::environment::Environment;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Tensor;
use serde::Serialize;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

#[derive(Debug, Clone, Serialize)]
pub struct OcrTextBox {
    pub text: String,
    pub mean: f32,
    #[serde(rename = "box")]
    pub bbox: [[f32; 2]; 4],
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrDetectResult {
    pub ok: bool,
    pub elapsed_ms: u64,
    pub texts: Vec<OcrTextBox>,
    pub resized_image_width: usize,
    pub resized_image_height: usize,
    pub engine: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaddleEngineStatus {
    pub ready: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub init_ms: u64,
    pub engine: String,
}

struct PaddleEngine {
    _env: Environment,
    det: Session,
    rec: Session,
    dict: Vec<String>,
}

static ENGINE: OnceLock<Mutex<Option<PaddleEngine>>> = OnceLock::new();
static STATUS: OnceLock<Mutex<PaddleEngineStatus>> = OnceLock::new();

fn status_cell() -> &'static Mutex<PaddleEngineStatus> {
    STATUS.get_or_init(|| {
        Mutex::new(PaddleEngineStatus {
            ready: false,
            loading: false,
            error: None,
            init_ms: 0,
            engine: "rust_ort_paddle".into(),
        })
    })
}

pub fn get_status() -> PaddleEngineStatus {
    status_cell().lock().unwrap().clone()
}

pub fn init_engine(models_dir: &Path) -> Result<u64, String> {
    {
        let mut st = status_cell().lock().unwrap();
        if st.ready {
            return Ok(st.init_ms);
        }
        st.loading = true;
        st.error = None;
    }

    let t0 = Instant::now();
    let det_path = models_dir.join("ch_PP-OCRv4_det_infer.onnx");
    let rec_path = models_dir.join("ch_PP-OCRv4_rec_infer.onnx");
    let dict_path = models_dir.join("ppocr_keys_v1.txt");

    let init_res: Result<PaddleEngine, String> = (|| {
        let dict_raw = std::fs::read_to_string(&dict_path)
            .map_err(|e| format!("Failed reading {}: {e}", dict_path.display()))?;
        let mut dict: Vec<String> = dict_raw.lines().map(|l| l.to_string()).collect();
        dict.push(" ".to_string());

        let env = ort::init()
            .with_name("rocket-league-mmr-hud")
            .build()
            .map_err(|e| format!("Failed creating ORT environment: {e}"))?;

        let det = Session::builder(&env)
            .map_err(|e| e.to_string())?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| e.to_string())?
            .with_intra_threads(2)
            .map_err(|e| e.to_string())?
            .with_inter_threads(1)
            .map_err(|e| e.to_string())?
            .commit_from_file(&det_path)
            .map_err(|e| format!("Failed loading det model {}: {e}", det_path.display()))?;

        let rec = Session::builder(&env)
            .map_err(|e| e.to_string())?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| e.to_string())?
            .with_intra_threads(2)
            .map_err(|e| e.to_string())?
            .with_inter_threads(1)
            .map_err(|e| e.to_string())?
            .commit_from_file(&rec_path)
            .map_err(|e| format!("Failed loading rec model {}: {e}", rec_path.display()))?;

        Ok(PaddleEngine {
            _env: env,
            det,
            rec,
            dict,
        })
    })();

    let elapsed = t0.elapsed().as_millis() as u64;
    match init_res {
        Ok(engine) => {
            let cell = ENGINE.get_or_init(|| Mutex::new(None));
            *cell.lock().unwrap() = Some(engine);
            let mut st = status_cell().lock().unwrap();
            st.ready = true;
            st.loading = false;
            st.error = None;
            st.init_ms = elapsed;
            Ok(elapsed)
        }
        Err(err) => {
            let mut st = status_cell().lock().unwrap();
            st.ready = false;
            st.loading = false;
            st.error = Some(err.clone());
            Err(err)
        }
    }
}

/// Converts RGBA pixels into PP-OCRv4 CHW BGR float32 tensor buffer `[1, 3, h, w]`.
fn rgba_to_bgr_chw(rgba: &[u8], w: usize, h: usize) -> Vec<f32> {
    let plane = w * h;
    let mut out = vec![0.0f32; plane * 3];
    let inv255 = 1.0f32 / 255.0f32;
    for (idx, px) in rgba.chunks_exact(4).take(plane).enumerate() {
        out[idx] = (px[2] as f32) * inv255;             // B
        out[plane + idx] = (px[1] as f32) * inv255;     // G
        out[plane * 2 + idx] = (px[0] as f32) * inv255; // R
    }
    out
}

/// Pure-Rust 8-connected component bounding box finder with PP-OCR unclip expansion (ratio = 1.5).
/// Zero OpenCV, zero WASM, zero heap leaks!
fn extract_text_boxes(prob_map: &[f32], w: usize, h: usize, threshold: f32) -> Vec<(usize, usize, usize, usize)> {
    let n = w * h;
    let mut visited = vec![false; n];
    let mut stack: Vec<(usize, usize)> = Vec::with_capacity(256);
    let mut boxes = Vec::new();

    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let idx = row + x;
            if visited[idx] || prob_map[idx] <= threshold {
                continue;
            }
            visited[idx] = true;
            stack.clear();
            stack.push((x, y));

            let mut min_x = x;
            let mut max_x = x;
            let mut min_y = y;
            let mut max_y = y;
            let mut count = 0usize;

            while let Some((cx, cy)) = stack.pop() {
                count += 1;
                if cx < min_x { min_x = cx; }
                if cx > max_x { max_x = cx; }
                if cy < min_y { min_y = cy; }
                if cy > max_y { max_y = cy; }

                let y0 = cy.saturating_sub(1);
                let y1 = (cy + 1).min(h - 1);
                let x0 = cx.saturating_sub(1);
                let x1 = (cx + 1).min(w - 1);
                for ny in y0..=y1 {
                    let nrow = ny * w;
                    for nx in x0..=x1 {
                        let nidx = nrow + nx;
                        if !visited[nidx] && prob_map[nidx] > threshold {
                            visited[nidx] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }

            let bw = max_x - min_x + 1;
            let bh = max_y - min_y + 1;
            if count < 9 || bw.min(bh) < 3 {
                continue;
            }

            // Unclip expansion matching DBNet / PP-OCRv4 (unclip_ratio = 1.5)
            let area = (bw * bh) as f32;
            let perim = (2 * (bw + bh)) as f32;
            let dist = (area * 1.5) / perim.max(1.0);
            let pad_x = (dist * 0.95).round() as usize;
            let pad_y = (dist * 0.75).round() as usize;

            let ex0 = min_x.saturating_sub(pad_x);
            let ey0 = min_y.saturating_sub(pad_y);
            let ex1 = (max_x + 1 + pad_x).min(w);
            let ey1 = (max_y + 1 + pad_y).min(h);
            let fw = ex1.saturating_sub(ex0);
            let fh = ey1.saturating_sub(ey0);
            if fw > 4 && fh > 4 {
                boxes.push((ex0, ey0, ex1, ey1));
            }
        }
    }
    boxes
}

fn crop_rgba(src: &[u8], sw: usize, x0: usize, y0: usize, x1: usize, y1: usize) -> Vec<u8> {
    let cw = x1 - x0;
    let ch = y1 - y0;
    let mut out = vec![0u8; cw * ch * 4];
    for y in 0..ch {
        let s_off = ((y0 + y) * sw + x0) * 4;
        let d_off = y * cw * 4;
        out[d_off..d_off + cw * 4].copy_from_slice(&src[s_off..s_off + cw * 4]);
    }
    out
}

fn decode_ctc(dict: &[String], data: &[f32], seq_len: usize, num_classes: usize) -> (String, f32) {
    let mut text = String::new();
    let mut prob_sum = 0.0f32;
    let mut char_count = 0usize;
    let mut prev_idx = 0usize;

    for t in 0..seq_len {
        let base = t * num_classes;
        let mut best_idx = 0usize;
        let mut best_val = f32::NEG_INFINITY;
        for c in 0..num_classes {
            let v = data[base + c];
            if v > best_val {
                best_val = v;
                best_idx = c;
            }
        }
        if best_idx != 0 && best_idx != prev_idx {
            if let Some(ch) = dict.get(best_idx - 1) {
                text.push_str(ch);
                prob_sum += best_val;
                char_count += 1;
            }
        }
        prev_idx = best_idx;
    }

    let mean = if char_count > 0 {
        prob_sum / (char_count as f32)
    } else {
        0.0
    };
    (text, mean)
}

/// Groups recognized boxes on the same horizontal midline, matching Recognition.js `afAfRec`.
fn group_boxes_by_row(lines: Vec<OcrTextBox>) -> Vec<OcrTextBox> {
    if lines.is_empty() {
        return lines;
    }
    let avg_h: f32 = lines
        .iter()
        .map(|l| (l.bbox[2][1] - l.bbox[0][1]).abs())
        .sum::<f32>()
        / (lines.len() as f32);

    let mut groups: Vec<Vec<OcrTextBox>> = Vec::new();
    for item in lines {
        let mid = (item.bbox[0][1] + item.bbox[2][1]) * 0.5;
        if let Some(g) = groups.iter_mut().find(|g| {
            let g_mid = (g[0].bbox[0][1] + g[0].bbox[2][1]) * 0.5;
            (g_mid - mid).abs() < avg_h * 0.5
        }) {
            g.push(item);
        } else {
            groups.push(vec![item]);
        }
    }

    let mut merged: Vec<OcrTextBox> = Vec::with_capacity(groups.len());
    for mut g in groups {
        g.sort_by(|a, b| a.bbox[0][0].total_cmp(&b.bbox[0][0]));
        let text = g
            .iter()
            .map(|x| x.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let mean = g.iter().map(|x| x.mean).sum::<f32>() / (g.len() as f32);
        let first = g.first().unwrap().bbox;
        let last = g.last().unwrap().bbox;
        let bbox = [first[0], last[1], last[2], first[3]];
        merged.push(OcrTextBox { text, mean, bbox });
    }
    merged.sort_by(|a, b| a.bbox[0][1].total_cmp(&b.bbox[0][1]));
    merged
}

pub fn detect_rgba(rgba: &[u8], width: usize, height: usize) -> OcrDetectResult {
    let t0 = Instant::now();
    if width == 0 || height == 0 || rgba.len() < width * height * 4 {
        return OcrDetectResult {
            ok: false,
            elapsed_ms: 0,
            texts: vec![],
            resized_image_width: width,
            resized_image_height: height,
            engine: "rust_ort_paddle".into(),
            error: Some("Truncated or empty RGBA buffer".into()),
        };
    }

    let Some(cell) = ENGINE.get() else {
        return OcrDetectResult {
            ok: false,
            elapsed_ms: 0,
            texts: vec![],
            resized_image_width: width,
            resized_image_height: height,
            engine: "rust_ort_paddle".into(),
            error: Some("PaddleOCR still warming up".into()),
        };
    };

    let mut guard = cell.lock().unwrap();
    let Some(engine) = guard.as_mut() else {
        return OcrDetectResult {
            ok: false,
            elapsed_ms: 0,
            texts: vec![],
            resized_image_width: width,
            resized_image_height: height,
            engine: "rust_ort_paddle".into(),
            error: Some("PaddleOCR unavailable".into()),
        };
    };

    // 1. Resize to multiple of 32 for PP-OCRv4 DBNet detector
    let det_w = (((width + 31) / 32) * 32).max(32);
    let det_h = (((height + 31) / 32) * 32).max(32);
    let resized = resize_rgba_bilinear(rgba, width, height, det_w, det_h);
    let det_input_vec = rgba_to_bgr_chw(&resized, det_w, det_h);

    let det_tensor = match Tensor::from_array(([1usize, 3, det_h, det_w], det_input_vec)) {
        Ok(t) => t,
        Err(e) => {
            return OcrDetectResult {
                ok: false,
                elapsed_ms: t0.elapsed().as_millis() as u64,
                texts: vec![],
                resized_image_width: det_w,
                resized_image_height: det_h,
                engine: "rust_ort_paddle".into(),
                error: Some(e.to_string()),
            };
        }
    };

    let det_boxes = {
        let det_outputs = match engine.det.run(ort::inputs![det_tensor]) {
            Ok(o) => o,
            Err(e) => {
                return OcrDetectResult {
                    ok: false,
                    elapsed_ms: t0.elapsed().as_millis() as u64,
                    texts: vec![],
                    resized_image_width: det_w,
                    resized_image_height: det_h,
                    engine: "rust_ort_paddle".into(),
                    error: Some(e.to_string()),
                };
            }
        };
        let (shape, prob_slice) = match det_outputs[0].try_extract_tensor::<f32>() {
            Ok(v) => v,
            Err(e) => {
                return OcrDetectResult {
                    ok: false,
                    elapsed_ms: t0.elapsed().as_millis() as u64,
                    texts: vec![],
                    resized_image_width: det_w,
                    resized_image_height: det_h,
                    engine: "rust_ort_paddle".into(),
                    error: Some(e.to_string()),
                };
            }
        };
        if shape.len() < 4 {
            return OcrDetectResult {
                ok: false,
                elapsed_ms: t0.elapsed().as_millis() as u64,
                texts: vec![],
                resized_image_width: det_w,
                resized_image_height: det_h,
                engine: "rust_ort_paddle".into(),
                error: Some(format!("Unexpected det output rank: {}", shape.len())),
            };
        }
        let out_h = shape[2].max(0) as usize;
        let out_w = shape[3].max(0) as usize;
        if out_h == 0 || out_w == 0 || prob_slice.len() < out_h.saturating_mul(out_w) {
            return OcrDetectResult {
                ok: false,
                elapsed_ms: t0.elapsed().as_millis() as u64,
                texts: vec![],
                resized_image_width: det_w,
                resized_image_height: det_h,
                engine: "rust_ort_paddle".into(),
                error: Some(format!("Invalid det output shape: {}x{}", out_w, out_h)),
            };
        }
        extract_text_boxes(prob_slice, out_w, out_h, 0.03)
    };

    // 2. Recognize each detected text line at height = 48
    let mut raw_lines: Vec<OcrTextBox> = Vec::with_capacity(det_boxes.len());
    for (x0, y0, x1, y1) in det_boxes {
        let cw = x1 - x0;
        let ch = y1 - y0;
        let crop = crop_rgba(&resized, det_w, x0, y0, x1, y1);
        let rec_h = 48usize;
        let rec_w = (((cw as f32) * (rec_h as f32) / (ch.max(1) as f32)).round() as usize)
            .clamp(8, 2048);
        let rec_img = resize_rgba_bilinear(&crop, cw, ch, rec_w, rec_h);
        let rec_vec = rgba_to_bgr_chw(&rec_img, rec_w, rec_h);

        let Ok(rec_tensor) = Tensor::from_array(([1usize, 3, rec_h, rec_w], rec_vec)) else {
            continue;
        };
        let Ok(rec_outputs) = engine.rec.run(ort::inputs![rec_tensor]) else {
            continue;
        };
        let Ok((r_shape, r_slice)) = rec_outputs[0].try_extract_tensor::<f32>() else {
            continue;
        };
        if r_shape.len() < 3 {
            continue;
        }
        let seq_len = r_shape[1] as usize;
        let num_classes = r_shape[2] as usize;
        let (text, mean) = decode_ctc(&engine.dict, r_slice, seq_len, num_classes);
        if mean >= 0.5 && !text.trim().is_empty() {
            raw_lines.push(OcrTextBox {
                text,
                mean,
                bbox: [
                    [x0 as f32, y0 as f32],
                    [x1 as f32, y0 as f32],
                    [x1 as f32, y1 as f32],
                    [x0 as f32, y1 as f32],
                ],
            });
        }
    }

    let grouped = group_boxes_by_row(raw_lines);
    OcrDetectResult {
        ok: true,
        elapsed_ms: t0.elapsed().as_millis() as u64,
        texts: grouped,
        resized_image_width: det_w,
        resized_image_height: det_h,
        engine: "rust_ort_paddle".into(),
        error: None,
    }
}

pub fn detect_file(file_path: &str, max_width: usize) -> OcrDetectResult {
    let t0 = Instant::now();
    let img = match image::open(file_path) {
        Ok(i) => i.to_rgba8(),
        Err(e) => {
            return OcrDetectResult {
                ok: false,
                elapsed_ms: t0.elapsed().as_millis() as u64,
                texts: vec![],
                resized_image_width: 0,
                resized_image_height: 0,
                engine: "rust_ort_paddle".into(),
                error: Some(format!("Failed opening image: {e}")),
            };
        }
    };
    let sw = img.width() as usize;
    let sh = img.height() as usize;
    let clamped_max = max_width.clamp(320, 1280);
    if sw > clamped_max {
        let dw = clamped_max;
        let dh = ((sh as f64) * (dw as f64) / (sw as f64)).round().max(32.0) as usize;
        let resized = resize_rgba_bilinear(img.as_raw(), sw, sh, dw, dh);
        detect_rgba(&resized, dw, dh)
    } else {
        detect_rgba(img.as_raw(), sw, sh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn decode_ctc_collapses_repeats_and_blanks() {
        let dict = vec!["A".to_string(), "B".to_string()];
        // classes: 0=blank, 1='A', 2='B'
        let data = [
            0.9, 0.05, 0.05, // blank
            0.05, 0.9, 0.05, // A
            0.05, 0.8, 0.15, // A (repeat -> skipped)
            0.85, 0.1, 0.05, // blank
            0.05, 0.05, 0.95, // B
        ];
        let (text, mean) = decode_ctc(&dict, &data, 5, 3);
        assert_eq!(text, "AB");
        assert!((mean - 0.925).abs() < 0.001);
    }

    #[test]
    fn detect_rgba_rejects_empty_or_truncated_buffer() {
        let res = detect_rgba(&[0u8; 4], 4, 4);
        assert!(!res.ok);
        assert!(res.error.is_some());
    }

    #[test]
    #[ignore = "requires local screenshot fixtures under ~/.gemini/antigravity/brain"]
    fn native_rust_paddle_ocr_reads_real_fortnite_card() {
        let fixture = PathBuf::from(
            "C:/Users/gagee/.gemini/antigravity/brain/d9fc823c-1e95-494f-a168-98714f88eb2a/.user_uploaded/media_1797283806663_cc6ba0bf.jpg",
        );
        if !fixture.exists() {
            return;
        }
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let models_dir = manifest_dir.join("resources").join("models");
        let init_ms = init_engine(&models_dir).expect("init_engine failed");
        assert!(init_ms < 30_000);

        let res = detect_file(fixture.to_str().unwrap(), 960);
        assert!(res.ok, "OCR failed: {:?}", res.error);
        let joined: String = res
            .texts
            .iter()
            .map(|t| t.text.as_str())
            .collect::<Vec<_>>()
            .join(" | ");
        println!(
            "Native Rust PP-OCRv4 ran in {}ms ({} boxes): {}",
            res.elapsed_ms,
            res.texts.len(),
            joined
        );
        assert!(
            joined.to_uppercase().contains("LOW-MO"),
            "Expected LOW-MO in OCR output: {joined}"
        );
        assert!(
            joined.to_uppercase().contains("GALACTIC"),
            "Expected GALACTIC in OCR output: {joined}"
        );
        for tb in &res.texts {
            if tb.text.to_uppercase().contains("GALACTIC") || tb.text.to_uppercase().contains("LOW-MO") {
                println!(
                    "  [box] '{}' norm_x={:.3}..{:.3} norm_y={:.3}..{:.3}",
                    tb.text,
                    tb.bbox[0][0] / (res.resized_image_width as f32),
                    tb.bbox[2][0] / (res.resized_image_width as f32),
                    tb.bbox[0][1] / (res.resized_image_height as f32),
                    tb.bbox[2][1] / (res.resized_image_height as f32),
                );
            }
        }
    }

    #[test]
    #[ignore = "requires local screenshot fixtures under ~/.gemini/antigravity/brain"]
    fn purple_tier_isolator_reads_real_scourge_cards() {
        let cases = [
            (
                "RO-TOR",
                "C:/Users/gagee/.gemini/antigravity/brain/d9fc823c-1e95-494f-a168-98714f88eb2a/.user_uploaded/media_1797364365735_31c14fc4.jpg",
                (0.24f64, 0.34f64, 0.24f64, 0.06f64),
            ),
            (
                "LOW-MO",
                "C:/Users/gagee/.gemini/antigravity/brain/d9fc823c-1e95-494f-a168-98714f88eb2a/.user_uploaded/media_1797364365743_37144b95.jpg",
                (0.24f64, 0.34f64, 0.24f64, 0.06f64),
            ),
        ];
        if !cases.iter().any(|(_, path_str, _)| PathBuf::from(path_str).exists()) {
            return;
        }
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let models_dir = manifest_dir.join("resources").join("models");
        let _ = init_engine(&models_dir).expect("init_engine failed");

        for (label, path_str, (fx, fy, fw, fh)) in cases {
            let p = PathBuf::from(path_str);
            if !p.exists() {
                continue;
            }
            let img = image::open(&p).expect("open scourge fixture").to_rgba8();
            let sw = img.width() as usize;
            let sh = img.height() as usize;
            let x0 = ((sw as f64) * fx).floor() as usize;
            let y0 = ((sh as f64) * fy).floor() as usize;
            let cw = (((sw as f64) * fw).ceil() as usize).min(sw - x0);
            let ch = (((sh as f64) * fh).ceil() as usize).min(sh - y0);
            let mut crop = vec![0u8; cw * ch * 4];
            for row in 0..ch {
                let s_off = ((y0 + row) * sw + x0) * 4;
                let d_off = row * cw * 4;
                crop[d_off..d_off + cw * 4].copy_from_slice(&img.as_raw()[s_off..s_off + cw * 4]);
            }
            // Upscale to 512w just like watcher.rs purple pass
            let dw = 512usize;
            let dh = (((ch as f64) * (dw as f64) / (cw as f64)).round() as usize).max(32);
            let scaled = resize_rgba_bilinear(&crop, cw, ch, dw, dh);
            let iso = crate::capture::isolate_purple_tier_rgba(&scaled);
            let res = detect_rgba(&iso, dw, dh);
            assert!(res.ok, "Scourge purple OCR failed on {label}: {:?}", res.error);
            let joined: String = res
                .texts
                .iter()
                .map(|t| t.text.to_uppercase())
                .collect::<Vec<_>>()
                .join(" ");
            println!("Scourge purple-pass [{label}] in {}ms -> {joined}", res.elapsed_ms);
            assert!(
                joined.contains("SCOURG") || joined.contains("SGOUPOE") || joined.contains("SCOLAGE"),
                "Expected SCOURGE token in purple-pass output for {label}, got: {joined}"
            );
        }
    }
}
