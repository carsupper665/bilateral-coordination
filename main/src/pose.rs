use image::imageops::{self, FilterType};
use ort::{environment::Environment, session::Session, value::TensorRef};
use serde::{Deserialize, Serialize};
use std::{error::Error, path::Path, sync::Mutex, time::Instant};

// 實機試拍後依實測調整
const PERSON_CONF: f32 = 0.5;
const KEYPOINT_CONF: f32 = 0.5;

const MODEL_SIZE: u32 = 640;
const PAD_VALUE: f32 = 114.0 / 255.0;
const CANDIDATES: usize = 8400;
const TORSO: [usize; 4] = [5, 6, 11, 12];

#[cfg(all(test, windows, feature = "torch"))]
const WARMUP: usize = 5;
#[cfg(all(test, windows, feature = "torch"))]
const SAMPLES: usize = 30;
// 原圖座標的歐氏距離；FP32 不同後端容許最多 5 px、信心值差 0.05。
#[cfg(all(test, windows, feature = "torch"))]
const MAX_DISTANCE_PX: f32 = 5.0;
#[cfg(all(test, windows, feature = "torch"))]
const MAX_CONFIDENCE_ERROR: f32 = 0.05;


// ort 一個程序只能建立一次環境，第二次 build 會失敗，所以全程序共用同一個。
static ENVIRONMENT: Mutex<Option<Environment>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PoseQuality {
    NoPerson,
    LowConfidence,
    Valid,
    UpperBody,
}

impl PoseQuality {
    pub(crate) fn is_trackable(self) -> bool {
        matches!(self, Self::Valid | Self::UpperBody)
    }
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
    session: Option<Session>,
    #[cfg(all(windows, feature = "torch"))]
    gpu: Option<tch::CModule>,
    #[cfg(all(windows, feature = "torch"))]
    model_path: std::path::PathBuf,
    pub(crate) provider: String,
    pub(crate) fallback_reason: Option<String>,
    input_buf: Vec<f32>,
}

impl PoseEngine {
    pub(crate) fn load(path: &Path, cpu_only: bool) -> Result<Self, String> {
        Self::try_load(path, cpu_only).map_err(|e| format!("姿態推論引擎載入失敗：{e}"))
    }

    fn try_load(path: &Path, cpu_only: bool) -> Result<Self, Box<dyn Error>> {
        #[cfg(all(windows, feature = "torch"))]
        let (gpu, fallback_reason) = if cpu_only {
            (None, None)
        } else {
            match Self::load_gpu(path) {
                Ok(module) => (Some(module), None),
                Err(error) => (None, Some(format!("GPU（tch）載入失敗：{error}"))),
            }
        };
        // 保留 T19 的非 Windows 原有錯誤字串契約；此平台不載入任何 GPU 後端。
        #[cfg(not(windows))]
        let fallback_reason = (!cpu_only).then(|| "TensorRT 載入失敗：此平台不支援 TensorRT".to_owned());
        #[cfg(all(windows, not(feature = "torch")))]
        let fallback_reason = (!cpu_only).then(|| "此版本使用 CPU 姿態推論".to_owned());
        #[cfg(all(windows, feature = "torch"))]
        let use_gpu = gpu.is_some();
        #[cfg(not(all(windows, feature = "torch")))]
        let use_gpu = false;
        Ok(Self {
            session: if use_gpu { None } else {
                Some(Self::load_cpu(path).map_err(|error| match &fallback_reason {
                    Some(reason) => format!("{reason}；CPU 載入失敗：{error}"),
                    None => format!("CPU 載入失敗：{error}"),
                })?)
            },
            #[cfg(all(windows, feature = "torch"))]
            gpu,
            #[cfg(all(windows, feature = "torch"))]
            model_path: path.to_owned(),
            provider: if use_gpu { "tch" } else { "CPU" }.into(),
            fallback_reason,
            input_buf: vec![PAD_VALUE; 3 * (MODEL_SIZE * MODEL_SIZE) as usize],
        })
    }

    fn load_cpu(path: &Path) -> Result<Session, Box<dyn Error>> {
        let env = {
            let mut shared = ENVIRONMENT.lock().unwrap_or_else(|e| e.into_inner());
            match &*shared {
                Some(env) => env.clone(),
                None => shared.insert(ort::environment::init().build()?).clone(),
            }
        };
        Ok(Session::builder(&env)?
            .with_execution_providers([ort::ep::CPU::default().build()])?
            .commit_from_file(path)?)
    }

    #[cfg(all(windows, feature = "torch"))]
    fn load_gpu(path: &Path) -> Result<tch::CModule, Box<dyn Error>> {
        preload_torch()?;
        if !tch::Cuda::is_available() {
            return Err("CUDA 無法使用，請檢查顯示卡與 libtorch DLL 路徑".into());
        }
        let model = torch_model_path(path, std::env::var_os("POSE_TORCH_MODEL"));
        let mut module = tch::CModule::load_on_device(model, tch::Device::Cuda(0))?;
        module.f_set_eval()?;
        Ok(module)
    }

    #[cfg(all(windows, feature = "torch"))]
    fn run_gpu(module: &tch::CModule, input: &[f32]) -> Result<Vec<f32>, Box<dyn Error>> {
        let _guard = tch::no_grad_guard();
        let input = tch::Tensor::f_from_slice(input)?
            .f_reshape([1, 3, i64::from(MODEL_SIZE), i64::from(MODEL_SIZE)])?
            .f_to_device(tch::Device::Cuda(0))?;
        let output = module.forward_ts(&[input])?;
        if output.size() != [1, 56, CANDIDATES as i64] {
            return Err(format!("非預期的模型輸出維度：{:?}", output.size()).into());
        }
        // 複製回 CPU 會等待 CUDA 完成；計時包含 H2D、模型與 D2H。
        let output = output.f_to_device(tch::Device::Cpu)?.f_contiguous()?;
        let mut data = vec![0.0_f32; 56 * CANDIDATES];
        let len = data.len();
        output.f_copy_data(&mut data, len)?;
        Ok(data)
    }

    fn run_model(&mut self) -> Result<Vec<f32>, Box<dyn Error>> {
        #[cfg(all(windows, feature = "torch"))]
        if let Some(module) = &self.gpu {
            match Self::run_gpu(module, &self.input_buf) {
                Ok(data) => return Ok(data),
                Err(error) => {
                    self.fallback_reason = Some(format!("GPU（tch）推論失敗：{error}"));
                    self.gpu = None;
                }
            }
        }
        #[cfg(all(windows, feature = "torch"))]
        if self.session.is_none() {
            self.session = Some(Self::load_cpu(&self.model_path)?);
            self.provider = "CPU".into();
        }
        let session = self.session.as_mut().ok_or("CPU 推論引擎尚未載入")?;
        let shape = [1usize, 3, MODEL_SIZE as usize, MODEL_SIZE as usize];
        let input = TensorRef::from_array_view((shape, self.input_buf.as_slice()))?;
        let outputs = session.run(ort::inputs![input])?;
        let (out_shape, data) = outputs[0].try_extract_tensor::<f32>()?;
        if **out_shape != [1, 56, CANDIDATES as i64] {
            return Err(format!("非預期的模型輸出維度：{out_shape:?}").into());
        }
        Ok(data.to_vec())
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

        let data = self.run_model()?;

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
            let quality = classify_pose(&kps, width, height);
            (Some(kps), quality)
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

fn classify_pose(keypoints: &[[f32; 3]; 17], width: u32, height: u32) -> PoseQuality {
    // unproject clamps predictions outside the image to the border.
    let visible = |i: usize| {
        let [x, y, confidence] = keypoints[i];
        confidence.is_finite()
            && confidence >= KEYPOINT_CONF
            && x > 0.0
            && y > 0.0
            && x < width as f32
            && y < height as f32
    };
    if !TORSO.into_iter().all(visible) {
        PoseQuality::LowConfidence
    } else if (13..=16).all(visible) {
        PoseQuality::Valid
    } else {
        PoseQuality::UpperBody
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
    fn upper_body_requires_both_shoulders_and_hips_inside_the_image() {
        let mut points = [[50.0, 50.0, 0.95]; 17];
        assert_eq!(classify_pose(&points, 100, 100), PoseQuality::Valid);
        points[15][1] = 100.0; // An ankle prediction outside the image was clamped.
        assert_eq!(classify_pose(&points, 100, 100), PoseQuality::UpperBody);
        points[12][2] = 0.2;
        assert_eq!(classify_pose(&points, 100, 100), PoseQuality::LowConfidence);
        points[12][2] = 0.95;
        points[5][0] = 0.0;
        assert_eq!(classify_pose(&points, 100, 100), PoseQuality::LowConfidence);
    }

    #[test]
    fn reports_cpu_provider_and_auto_fallback_with_real_model() {
        let model = Path::new(env!("CARGO_MANIFEST_DIR")).with_file_name("models").join("yolo11n-pose.onnx");
        let engine = PoseEngine::load(&model, true).unwrap();
        assert_eq!(engine.provider, "CPU");
        assert_eq!(engine.fallback_reason, None);
        #[cfg(not(windows))]
        {
            let engine = PoseEngine::load(&model, false).unwrap();
            assert_eq!(engine.provider, "CPU");
            assert_eq!(engine.fallback_reason.as_deref(), Some("TensorRT 載入失敗：此平台不支援 TensorRT"));
        }
    }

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
            (PoseQuality::UpperBody, true)
        );

        let full = image::load_from_memory(&read("full_body.jpg")).unwrap();
        let cropped = full.crop_imm(0, 0, 190, 365);
        let mut jpeg = std::io::Cursor::new(Vec::new());
        cropped.write_to(&mut jpeg, image::ImageFormat::Jpeg).unwrap();
        assert_eq!(
            engine.infer(jpeg.get_ref()).unwrap().quality,
            PoseQuality::UpperBody
        );

        let no_shoulders = engine.infer(&read("no_shoulders.jpg")).unwrap();
        println!("no_shoulders.jpg quality: {:?}", no_shoulders.quality);
        assert!(matches!(no_shoulders.quality, PoseQuality::LowConfidence | PoseQuality::NoPerson));

        let empty = engine.infer(&read("empty.jpg")).unwrap();
        assert_eq!((empty.width, empty.height), (640, 480));
        assert_eq!(
            (empty.quality, empty.keypoints),
            (PoseQuality::NoPerson, None)
        );

        assert!(engine.infer(&[0xFF, 0xD8, 0x00, 0x11, 0x22]).is_err());
        assert!(engine.infer(&[]).is_err());
    }

    #[cfg(all(windows, feature = "torch"))]
    #[test]
    fn tch_gpu_matches_ort_cpu_and_reports_warm_timings() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let model = root.with_file_name("models").join("yolo11n-pose.onnx");
        let data_dir = root.with_file_name("tools").join("testdata/pose");
        let jpeg = std::fs::read(data_dir.join("full_body.jpg")).unwrap();
        let started = Instant::now();
        let mut gpu = PoseEngine::load(&model, false).unwrap();
        println!("tch 模型載入 {:.3} ms（不建立 TensorRT engine）", started.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(gpu.provider, "tch", "GPU 不得以 CPU 備援通過：{:?}", gpu.fallback_reason);
        let mut cpu = PoseEngine::load(&model, true).unwrap();
        for _ in 0..WARMUP {
            gpu.infer(&jpeg).unwrap();
            cpu.infer(&jpeg).unwrap();
        }
        let gpu_result = gpu.infer(&jpeg).unwrap();
        let cpu_result = cpu.infer(&jpeg).unwrap();
        assert_eq!(gpu_result.quality, PoseQuality::Valid);
        assert_eq!(gpu_result.quality, cpu_result.quality);
        for (index, (a, b)) in gpu_result.keypoints.unwrap().iter()
            .zip(cpu_result.keypoints.unwrap().iter()).enumerate()
        {
            let distance = (a[0] - b[0]).hypot(a[1] - b[1]);
            assert!(distance <= MAX_DISTANCE_PX, "關節 {index} 距離誤差 {distance} px");
            assert!((a[2] - b[2]).abs() <= MAX_CONFIDENCE_ERROR, "關節 {index} 信心值誤差超過門檻");
        }
        let video = std::fs::read(data_dir.join("sample.mjpeg")).unwrap();
        let mut frames = Vec::new();
        let mut offset = 0;
        while let Some(start) = video[offset..].windows(2).position(|w| w == [0xff, 0xd8]) {
            let start = offset + start;
            let end = start + 2 + video[start + 2..].windows(2)
                .position(|w| w == [0xff, 0xd9]).expect("影片 JPEG 必須完整") + 2;
            frames.push(&video[start..end]);
            offset = end;
        }
        assert!(!frames.is_empty());
        for (name, engine) in [("tch GPU", &mut gpu), ("ort CPU", &mut cpu)] {
            for (source, images) in [("full_body.jpg", vec![jpeg.as_slice()]), ("sample.mjpeg", frames.clone())] {
                let mut timings = Vec::with_capacity(SAMPLES);
                for index in 0..SAMPLES {
                    let started = Instant::now();
                    engine.infer(images[index % images.len()]).unwrap();
                    timings.push(started.elapsed().as_secs_f64() * 1000.0);
                }
                let fps = 1000.0 * SAMPLES as f64 / timings.iter().sum::<f64>();
                timings.sort_by(f64::total_cmp);
                let p50 = (timings[SAMPLES / 2 - 1] + timings[SAMPLES / 2]) / 2.0;
                let p95 = timings[(SAMPLES * 95).div_ceil(100) - 1];
                println!("{name} {source}: 暖機 {WARMUP} 幀，{SAMPLES} 幀 p50={p50:.3} ms p95={p95:.3} ms FPS={fps:.2}（含前後處理與傳輸）");
            }
        }
        assert_eq!(gpu.provider, "tch", "測試期間 GPU 不得退回 CPU：{:?}", gpu.fallback_reason);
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

#[cfg(all(windows, feature = "torch"))]
fn preload_torch() -> Result<(), Box<dyn Error>> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryW(path: *const u16) -> *mut std::ffi::c_void;
    }
    let error = "找不到 libtorch（torch_cuda.dll 等），請在設定頁 DLL 路徑填 PyTorch 的 torch\\lib 資料夾";
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    if let Some(path) = torch_first(&std::env::var_os("PATH").unwrap_or_default()) {
        std::env::set_var("PATH", path);
    }
    unsafe {
        // 保留載入的模組供後續 tch 使用；沿用外殼套用 DLL_PATHS 後的 PATH。
        for dll in ["torch.dll", "torch_cpu.dll", "torch_cuda.dll", "c10_cuda.dll"] {
            if LoadLibraryW(wide(std::ffi::OsStr::new(dll)).as_ptr()).is_null() {
                return Err(error.into());
            }
        }
    }
    Ok(())
}

/// 把 libtorch 的資料夾移到 PATH 最前面：系統 CUDA 的同名 DLL 版本不同，排在前面會讓 torch_cuda.dll 載入失敗。
#[cfg(any(test, all(windows, feature = "torch")))]
fn torch_first(path: &std::ffi::OsStr) -> Option<std::ffi::OsString> {
    let mut entries: Vec<_> = std::env::split_paths(path).collect();
    let index = entries.iter().position(|dir| dir.join("torch_cuda.dll").is_file())?;
    let torch = entries.remove(index);
    entries.insert(0, torch);
    std::env::join_paths(entries).ok()
}

#[cfg(any(windows, test))]
#[cfg(any(test, all(windows, feature = "torch")))]
fn torch_model_path(onnx: &Path, override_path: Option<std::ffi::OsString>) -> std::path::PathBuf {
    override_path.filter(|v| !v.is_empty()).map(std::path::PathBuf::from)
        .unwrap_or_else(|| onnx.with_file_name("yolo11n-pose.torchscript"))
}

#[cfg(test)]
mod portable_torch_tests {
    use super::*;

    #[test]
    fn torch_folder_goes_before_other_cuda_folders() {
        let root = std::env::temp_dir().join(format!("torch-first-{}", std::process::id()));
        let [cuda, torch, other] = ["cuda", "torch", "other"].map(|name| root.join(name));
        std::fs::create_dir_all(&torch).unwrap();
        std::fs::write(torch.join("torch_cuda.dll"), []).unwrap();
        let path = std::env::join_paths([&cuda, &torch, &other]).unwrap();
        let moved = torch_first(&path);
        let missing = torch_first(&std::env::join_paths([&cuda, &other]).unwrap());
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(moved, Some(std::env::join_paths([&torch, &cuda, &other]).unwrap()));
        assert_eq!(missing, None);
    }

    #[test]
    fn torch_model_follows_onnx_unless_overridden() {
        for onnx in ["models/yolo11n-pose.onnx", "custom/model.onnx", "model.onnx", "中文 %/custom.onnx"] {
            let onnx = Path::new(onnx);
            let expected = onnx.with_file_name("yolo11n-pose.torchscript");
            assert_eq!(torch_model_path(onnx, None), expected);
            assert_eq!(torch_model_path(onnx, Some("".into())), expected);
            assert_eq!(torch_model_path(onnx, Some("override/model.torchscript".into())), Path::new("override/model.torchscript"));
        }
    }
}
