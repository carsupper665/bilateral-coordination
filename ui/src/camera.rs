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
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

const FRAME_INTERVAL: Duration = Duration::from_nanos(1_000_000_000 / 30);
const RETRY_INTERVAL: Duration = Duration::from_secs(1);

pub fn start(debug: bool, inputs: mpsc::Sender<Input>, started_at: Instant) {
    if debug {
        if let Some(path) = std::env::var_os("CAMERA_FILE").filter(|v| !v.is_empty()) {
            std::thread::spawn(move || stream_file(PathBuf::from(path), inputs, started_at));
            return;
        }
    }
    let index = std::env::var("CAMERA_INDEX")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    std::thread::spawn(move || stream_camera(index, inputs, started_at));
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

fn stream_file(path: PathBuf, inputs: mpsc::Sender<Input>, started_at: Instant) {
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
    loop {
        for frame in &frames {
            let now = Instant::now();
            if next_tick > now {
                std::thread::sleep(next_tick - now);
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

fn stream_camera(index: u32, inputs: mpsc::Sender<Input>, started_at: Instant) {
    let target = CameraFormat::new(Resolution::new(640, 480), FrameFormat::MJPEG, 30);
    let requested = RequestedFormat::new::<RgbFormat>(RequestedFormatType::Closest(target));
    loop {
        if inputs.is_closed() {
            return;
        }
        let mut camera =
            match Camera::new(CameraIndex::Index(index), requested).and_then(|mut cam| {
                cam.open_stream()?;
                Ok(cam)
            }) {
                Ok(cam) => cam,
                Err(error) => {
                    eprintln!("Failed to open camera {index}: {error}");
                    std::thread::sleep(RETRY_INTERVAL);
                    continue;
                }
            };
        let actual = camera.camera_format().format();
        if actual != FrameFormat::MJPEG {
            eprintln!("Camera {index} format is {actual:?}, expected MJPEG; stopping capture");
            return;
        }
        loop {
            let frame = match camera.frame() {
                Ok(frame) => frame,
                Err(error) => {
                    eprintln!("Camera {index} stream error: {error}");
                    break;
                }
            };
            if frame.source_frame_format() != FrameFormat::MJPEG {
                eprintln!("Camera {index} delivered non-MJPEG frame; stopping capture");
                return;
            }
            let capture_us = started_at.elapsed().as_micros() as u64;
            let jpeg = frame.buffer().to_vec();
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
}
