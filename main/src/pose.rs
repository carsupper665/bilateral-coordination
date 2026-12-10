use image::imageops::{self, FilterType};
use ort::{environment::Environment, session::Session, value::TensorRef};
use serde::{Deserialize, Serialize};
use std::{error::Error, ops::RangeInclusive, path::Path, sync::Mutex, time::Instant};

// 實機試拍後依實測調整
const PERSON_CONF: f32 = 0.5;
const KEYPOINT_CONF: f32 = 0.5;

const MODEL_SIZE: u32 = 640;
const PAD_VALUE: f32 = 114.0 / 255.0;
const CANDIDATES: usize = 8400;
const LOWER_BODY: RangeInclusive<usize> = 11..=16;

// ort 一個程序只能建立一次環境，第二次 build 會失敗，所以全程序共用同一個。
static ENVIRONMENT: Mutex<Option<Environment>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PoseQuality {
    NoPerson,
    LowConfidence,
    Valid,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PoseResult {
    pub width: u32,
    pub height: u32,
    pub keypoints: Option<[[f32; 3]; 17]>,
    pub quality: PoseQuality,
    pub infer_ms: u64,
}

pub(crate) struct PoseEngine {
    session: Session,
    input_buf: Vec<f32>,
}

impl PoseEngine {
    pub(crate) fn load(path: &Path, cpu_only: bool) -> Result<Self, String> {
        Self::try_load(path, cpu_only).map_err(|e| e.to_string())
    }

    fn try_load(path: &Path, cpu_only: bool) -> Result<Self, Box<dyn Error>> {
        let env = {
            let mut shared = ENVIRONMENT.lock().unwrap_or_else(|e| e.into_inner());
            match &*shared {
                Some(env) => env.clone(),
                None => shared.insert(ort::environment::init().build()?).clone(),
            }
        };
        let mut providers = Vec::new();
        #[cfg(windows)]
        if !cpu_only {
            let cache_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                .with_file_name("data")
                .join("trt-cache");
            std::fs::create_dir_all(&cache_dir)?;
            providers.push(
                ort::ep::TensorRT::default()
                    .with_engine_cache(true)
                    .with_engine_cache_path(cache_dir.to_string_lossy())
                    .build(),
            );
        }
        #[cfg(not(windows))]
        let _ = cpu_only;
        providers.push(ort::ep::CPU::default().build());

        Ok(Self {
            session: Session::builder(&env)?
                .with_execution_providers(providers)?
                .commit_from_file(path)?,
            input_buf: vec![PAD_VALUE; 3 * (MODEL_SIZE * MODEL_SIZE) as usize],
        })
    }

    pub(crate) fn infer(&mut self, jpeg: &[u8]) -> Result<PoseResult, String> {
        self.try_infer(jpeg)
            .map(|(_, res)| res)
            .map_err(|e| e.to_string())
    }

    fn try_infer(&mut self, jpeg: &[u8]) -> Result<(f32, PoseResult), Box<dyn Error>> {
        let started = Instant::now();
        let rgb = image::load_from_memory_with_format(jpeg, image::ImageFormat::Jpeg)?.into_rgb8();
        let (width, height) = rgb.dimensions();
        if width == 0 || height == 0 {
            return Err("影像尺寸無效".into());
        }

        let (_, sw, sh, pad_x, pad_y) = letterbox_params(width, height);
        let resized = if sw == width && sh == height {
            rgb
        } else {
            imageops::resize(&rgb, sw, sh, FilterType::Triangle)
        };

        self.input_buf.fill(PAD_VALUE);
        let plane = (MODEL_SIZE * MODEL_SIZE) as usize;
        for (x, y, pixel) in resized.enumerate_pixels() {
            let idx = ((pad_y + y) * MODEL_SIZE + pad_x + x) as usize;
            for (ch, &v) in pixel.0.iter().enumerate() {
                self.input_buf[ch * plane + idx] = f32::from(v) / 255.0;
            }
        }

        let shape = [1usize, 3, MODEL_SIZE as usize, MODEL_SIZE as usize];
        let input = TensorRef::from_array_view((shape, self.input_buf.as_slice()))?;
        let outputs = self.session.run(ort::inputs![input])?;
        let (out_shape, data) = outputs[0].try_extract_tensor::<f32>()?;
        if **out_shape != [1, 56, CANDIDATES as i64] {
            return Err(format!("非預期的模型輸出維度：{out_shape:?}").into());
        }

        let (mut best_col, mut best_conf) = (0, f32::NEG_INFINITY);
        for (col, &conf) in data[4 * CANDIDATES..5 * CANDIDATES].iter().enumerate() {
            if conf > best_conf {
                (best_col, best_conf) = (col, conf);
            }
        }

        let (keypoints, quality) = if !best_conf.is_finite() || best_conf < PERSON_CONF {
            (None, PoseQuality::NoPerson)
        } else {
            let kps: [[f32; 3]; 17] = std::array::from_fn(|k| {
                let b = 5 + k * 3;
                let (x, y) = unproject(
                    data[b * CANDIDATES + best_col],
                    data[(b + 1) * CANDIDATES + best_col],
                    width,
                    height,
                );
                [x, y, data[(b + 2) * CANDIDATES + best_col]]
            });
            let low = kps[LOWER_BODY]
                .iter()
                .any(|kp| !kp[2].is_finite() || kp[2] < KEYPOINT_CONF);
            let q = if low {
                PoseQuality::LowConfidence
            } else {
                PoseQuality::Valid
            };
            (Some(kps), q)
        };

        let infer_ms = started.elapsed().as_millis() as u64;
        Ok((
            best_conf,
            PoseResult {
                width,
                height,
                keypoints,
                quality,
                infer_ms,
            },
        ))
    }
}

fn letterbox_params(width: u32, height: u32) -> (f32, u32, u32, u32, u32) {
    let scale = (MODEL_SIZE as f32 / width as f32).min(MODEL_SIZE as f32 / height as f32);
    let sw = ((width as f32 * scale).round() as u32).clamp(1, MODEL_SIZE);
    let sh = ((height as f32 * scale).round() as u32).clamp(1, MODEL_SIZE);
    (scale, sw, sh, (MODEL_SIZE - sw) / 2, (MODEL_SIZE - sh) / 2)
}

fn unproject(x: f32, y: f32, width: u32, height: u32) -> (f32, f32) {
    let (scale, _, _, pad_x, pad_y) = letterbox_params(width, height);
    let ox = ((x - pad_x as f32) / scale).clamp(0.0, width as f32);
    let oy = ((y - pad_y as f32) / scale).clamp(0.0, height as f32);
    (ox, oy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infers_full_body_occluded_empty_and_rejects_corrupt_jpeg() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let model = root.with_file_name("models").join("yolo11n-pose.onnx");
        let mut engine = PoseEngine::load(&model, true).expect("load model");
        let dir = root.with_file_name("tools").join("testdata/pose");
        let read = |name: &str| std::fs::read(dir.join(name)).unwrap();

        let (person_conf, res) = engine.try_infer(&read("full_body.jpg")).unwrap();
        assert_eq!((res.width, res.height), (190, 670));
        assert_eq!(res.quality, PoseQuality::Valid);
        assert!((person_conf - 0.902).abs() <= 0.05);
        let kps = res.keypoints.expect("full_body keypoints");
        for [x, y, _] in kps {
            assert!((0.0..=190.0).contains(&x) && (0.0..=670.0).contains(&y));
        }
        for (idx, ex, ey, ec) in [
            (11, 106.9_f32, 319.9_f32, 0.995_f32),
            (12, 54.3, 322.6, 0.993),
            (13, 135.6, 420.4, 0.991),
            (14, 52.6, 424.7, 0.988),
            (15, 149.6, 518.6, 0.933),
            (16, 40.3, 522.1, 0.915),
        ] {
            let [x, y, c] = kps[idx];
            assert!((x - ex).abs() <= 5.0 && (y - ey).abs() <= 5.0 && (c - ec).abs() <= 0.05);
        }

        let occ = engine.infer(&read("occluded.jpg")).unwrap();
        assert_eq!(
            (occ.quality, occ.keypoints.is_some()),
            (PoseQuality::LowConfidence, true)
        );

        let empty = engine.infer(&read("empty.jpg")).unwrap();
        assert_eq!((empty.width, empty.height), (640, 480));
        assert_eq!(
            (empty.quality, empty.keypoints),
            (PoseQuality::NoPerson, None)
        );

        assert!(engine.infer(&[0xFF, 0xD8, 0x00, 0x11, 0x22]).is_err());
        assert!(engine.infer(&[]).is_err());
    }

    #[test]
    fn letterbox_maps_non_square_coordinates_back_inside_image() {
        for (w, h) in [(190, 670), (640, 480), (1920, 1080)] {
            let (scale, _, _, pad_x, pad_y) = letterbox_params(w, h);
            let (cx, cy) = (
                pad_x as f32 + (w as f32 * scale) * 0.5,
                pad_y as f32 + (h as f32 * scale) * 0.5,
            );
            let (ox, oy) = unproject(cx, cy, w, h);
            assert!((ox - w as f32 * 0.5).abs() <= 1.0 && (oy - h as f32 * 0.5).abs() <= 1.0);
            for (rx, ry) in [(0.0, 0.0), (640.0, 640.0), (-10.0, 700.0)] {
                let (ux, uy) = unproject(rx, ry, w, h);
                assert!((0.0..=w as f32).contains(&ux) && (0.0..=h as f32).contains(&uy));
            }
        }
    }
}
