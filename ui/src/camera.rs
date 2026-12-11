use base64::{engine::general_purpose::STANDARD, Engine as _};
use main::Input;
use nokhwa::{
    pixel_format::RgbFormat,
    utils::{
        CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType, Resolution,
    },
    Camera,
};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter};
use tokio::sync::mpsc;

static STOP: AtomicBool = AtomicBool::new(false);
pub fn stop() { STOP.store(true, Ordering::Release); }

const FRAME_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 30);
const PREVIEW_INTERVAL: Duration = Duration::from_nanos(1_000_000_000_u64.div_ceil(15));
const RETRY_INTERVAL: Duration = Duration::from_secs(1);

pub fn start(_debug: bool, inputs: mpsc::Sender<Input>, app: AppHandle, started_at: Instant) -> std::thread::JoinHandle<()> {
    {
        if let Some(path) = std::env::var_os("CAMERA_FILE").filter(|v| !v.is_empty()) {
            return std::thread::spawn(move || {
                stream_file_inner(PathBuf::from(path), inputs, Some(app), started_at)
            });
        }
    }
    let index = std::env::var("CAMERA_INDEX")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    std::thread::spawn(move || stream_camera(index, inputs, app, started_at))
}

fn allow_preview(next_at: &mut Option<Instant>, now: Instant) -> bool {
    if let Some(target) = *next_at {
        if now < target {
            return false;
        }
        let next = target + PREVIEW_INTERVAL;
        *next_at = Some(if now >= next {
            now + PREVIEW_INTERVAL
        } else {
            next
        });
    } else {
        *next_at = Some(now + PREVIEW_INTERVAL);
    }
    true
}

fn emit_preview(app: &AppHandle, next_at: &mut Option<Instant>, now: Instant, jpeg: &[u8]) {
    if allow_preview(next_at, now) {
        let encoded = STANDARD.encode(jpeg);
        if let Err(error) = app.emit("camera-preview", encoded) {
            eprintln!("Failed to emit camera-preview: {error}");
        }
    }
}

fn split_mjpeg(mut bytes: &[u8]) -> Vec<Vec<u8>> {
    let find = |buf: &[u8], marker: [u8; 2]| buf.windows(2).position(|w| w == marker);
    let mut frames = Vec::new();
    while let Some(start) = find(bytes, [0xFF, 0xD8]) {
        let Some(end_rel) = find(&bytes[start + 2..], [0xFF, 0xD9]) else {
            break;
        };
        let end = start + 2 + end_rel + 2;
        frames.push(bytes[start..end].to_vec());
        bytes = &bytes[end..];
    }
    frames
}

#[cfg(test)]
fn stream_file(path: PathBuf, inputs: mpsc::Sender<Input>, started_at: Instant) {
    stream_file_inner(path, inputs, None, started_at);
}

fn stream_file_inner(
    path: PathBuf,
    inputs: mpsc::Sender<Input>,
    app: Option<AppHandle>,
    started_at: Instant,
) {
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("Failed to read CAMERA_FILE {}: {error}", path.display());
            return;
        }
    };
    let frames = split_mjpeg(&bytes);
    drop(bytes);
    if frames.is_empty() {
        eprintln!("No MJPEG frames found in {}", path.display());
        return;
    }
    let mut next_tick = Instant::now();
    let mut next_preview = None;
    loop {
        for frame in &frames {
            if STOP.load(Ordering::Acquire) { return; }
            let now = Instant::now();
            if next_tick > now {
                std::thread::sleep(next_tick - now);
            }
            if let Some(app) = &app {
                emit_preview(app, &mut next_preview, Instant::now(), frame);
            }
            let capture_us = started_at.elapsed().as_micros() as u64;
            if inputs
                .blocking_send(Input::CameraFrame {
                    capture_us,
                    jpeg: frame.clone(),
                })
                .is_err()
            {
                return;
            }
            next_tick += FRAME_INTERVAL;
            let after = Instant::now();
            if after > next_tick + FRAME_INTERVAL {
                next_tick = after;
            }
        }
    }
}

/// Opens the camera, preferring 640x480 MJPEG; webcams that only offer raw YUYV
/// (common on cheap UVC cameras) fall back to 640x480 YUYV.
fn open_camera(index: u32) -> Result<Camera, nokhwa::NokhwaError> {
    let mut last = None;
    for format in [FrameFormat::MJPEG, FrameFormat::YUYV] {
        let target = CameraFormat::new(Resolution::new(640, 480), format, 30);
        let requested = RequestedFormat::new::<RgbFormat>(RequestedFormatType::Closest(target));
        match Camera::new(CameraIndex::Index(index), requested).and_then(|mut cam| {
            cam.open_stream()?;
            Ok(cam)
        }) {
            Ok(cam) => return Ok(cam),
            Err(error) => last = Some(error),
        }
    }
    Err(last.expect("at least one format was tried"))
}

/// Converts one YUYV 4:2:2 frame to RGB (BT.601) and encodes it as JPEG.
fn yuyv_to_jpeg(yuyv: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let rgb = yuyv_to_rgb(yuyv, width, height)?;
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
        .encode(&rgb, width, height, image::ExtendedColorType::Rgb8)
        .ok()?;
    Some(out)
}

fn yuyv_to_rgb(yuyv: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let pixels = (width as usize).checked_mul(height as usize)?;
    if !width.is_multiple_of(2) || yuyv.len() < pixels * 2 {
        return None;
    }
    let mut rgb = Vec::with_capacity(pixels * 3);
    let px = |y: u8, u: u8, v: u8, out: &mut Vec<u8>| {
        let c = y as f32 - 16.0;
        let d = u as f32 - 128.0;
        let e = v as f32 - 128.0;
        let clamp = |x: f32| x.round().clamp(0.0, 255.0) as u8;
        out.push(clamp(1.164 * c + 1.596 * e));
        out.push(clamp(1.164 * c - 0.392 * d - 0.813 * e));
        out.push(clamp(1.164 * c + 2.017 * d));
    };
    for q in yuyv[..pixels * 2].chunks_exact(4) {
        px(q[0], q[1], q[3], &mut rgb);
        px(q[2], q[1], q[3], &mut rgb);
    }
    Some(rgb)
}

fn stream_camera(index: u32, inputs: mpsc::Sender<Input>, app: AppHandle, started_at: Instant) {
    let mut next_preview = None;
    loop {
        if STOP.load(Ordering::Acquire) || inputs.is_closed() {
            return;
        }
        let mut camera = match open_camera(index) {
            Ok(cam) => cam,
            Err(error) => {
                eprintln!("Failed to open camera {index}: {error}");
                std::thread::sleep(RETRY_INTERVAL);
                continue;
            }
        };
        let actual = camera.camera_format();
        if !matches!(actual.format(), FrameFormat::MJPEG | FrameFormat::YUYV) {
            eprintln!("Camera {index} format is {:?}, expected MJPEG or YUYV; stopping capture", actual.format());
            return;
        }
        eprintln!("Camera {index} opened: {actual}");
        loop {
            if STOP.load(Ordering::Acquire) {
                let _ = camera.stop_stream();
                return;
            }
            let frame = match camera.frame() {
                Ok(frame) => frame,
                Err(error) => {
                    eprintln!("Camera {index} stream error: {error}");
                    break;
                }
            };
            let capture_us = started_at.elapsed().as_micros() as u64;
            let jpeg = match frame.source_frame_format() {
                FrameFormat::MJPEG => frame.buffer().to_vec(),
                FrameFormat::YUYV => {
                    let res = frame.resolution();
                    match yuyv_to_jpeg(frame.buffer(), res.width(), res.height()) {
                        Some(jpeg) => jpeg,
                        None => {
                            eprintln!("Camera {index} delivered a bad YUYV frame; skipped");
                            continue;
                        }
                    }
                }
                other => {
                    eprintln!("Camera {index} delivered {other:?} frame; stopping capture");
                    return;
                }
            };
            emit_preview(&app, &mut next_preview, Instant::now(), &jpeg);
            if inputs
                .blocking_send(Input::CameraFrame { capture_us, jpeg })
                .is_err()
            {
                return;
            }
        }
        std::thread::sleep(RETRY_INTERVAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use main::{Command, Config, Event};
    use std::path::Path;

    fn sample_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .with_file_name("tools")
            .join("testdata/pose/sample.mjpeg")
    }

    #[test]
    fn yuyv_frames_convert_to_rgb_and_jpeg() {
        // 2x1: black-ish then white-ish, neutral chroma.
        let rgb = yuyv_to_rgb(&[16, 128, 235, 128], 2, 1).unwrap();
        assert_eq!(rgb, vec![0, 0, 0, 255, 255, 255]);
        assert!(yuyv_to_rgb(&[16, 128, 235], 2, 1).is_none(), "short buffer");
        assert!(yuyv_to_rgb(&[16, 128, 235, 128, 0, 0], 3, 1).is_none(), "odd width");
        let frame = vec![128u8; 640 * 480 * 2];
        let jpeg = yuyv_to_jpeg(&frame, 640, 480).unwrap();
        assert!(jpeg.starts_with(&[0xFF, 0xD8]) && jpeg.ends_with(&[0xFF, 0xD9]));
    }

    #[test]
    fn splits_sample_mjpeg_into_thirty_frames_and_drops_trailing_partial() {
        let mut bytes = std::fs::read(sample_path()).unwrap();
        let frames = split_mjpeg(&bytes);
        assert_eq!(frames.len(), 30);
        for frame in &frames {
            assert!(frame.starts_with(&[0xFF, 0xD8]) && frame.ends_with(&[0xFF, 0xD9]));
        }
        bytes.extend_from_slice(&[0xFF, 0xD8, 0x12, 0x34, 0x56]);
        assert_eq!(split_mjpeg(&bytes), frames);
    }

    #[tokio::test]
    async fn file_source_delivers_camera_frames_to_core() {
        let cfg = Config {
            database_url: "sqlite::memory:".into(),
            ..Config::default()
        };
        let mut core = main::spawn(cfg).await.unwrap();
        let _ = core.events.recv().await.unwrap();

        let inputs = core.inputs.clone();
        let worker = std::thread::spawn(move || stream_file(sample_path(), inputs, Instant::now()));

        let mut count = 0;
        for _ in 0..50 {
            core.commands.send(Command::Ping).await.unwrap();
            if let Some(Event::DeviceStatus { camera_inputs, .. }) = core.events.recv().await {
                count = camera_inputs;
            }
            let _ = (core.events.recv().await, core.events.recv().await);
            if count >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(count >= 2);
        drop(core);
        drop(worker);
    }

    #[test]
    fn preview_throttle_allows_at_most_fifteen_frames_out_of_thirty_in_one_second() {
        let start = Instant::now();
        let mut next_at = None;
        let allowed = (0..30)
            .filter(|&i| allow_preview(&mut next_at, start + FRAME_INTERVAL * i))
            .count();
        assert!((1..=15).contains(&allowed), "allowed={allowed}");

        let mut burst_next = None;
        let burst_allowed = (0..60)
            .filter(|&i| allow_preview(&mut burst_next, start + Duration::from_millis(16 * i)))
            .count();
        assert!(burst_allowed <= 15, "burst_allowed={burst_allowed}");
    }
}
