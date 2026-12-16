use crate::{pose::PoseQuality, sensor::SensorFrame};
use std::fmt::Write;
use tokio::time::{Duration, Instant};

const SAMPLE_INTERVAL: Duration = Duration::from_millis(100);
const MAX_POSE_AGE: Duration = Duration::from_secs(1);
const JOINTS: [(usize, &str); 8] = [
    (5, "left_shoulder"), (6, "right_shoulder"),
    (11, "left_hip"), (12, "right_hip"),
    (13, "left_knee"), (14, "right_knee"),
    (15, "left_ankle"), (16, "right_ankle"),
];

pub(crate) struct PoseReading {
    pub at: Instant,
    pub frame_id: u64,
    pub size: (u32, u32),
    pub quality: PoseQuality,
    pub keypoints: Option<[[f32; 3]; 17]>,
}

pub(crate) struct SessionRecording {
    started: Instant,
    last_sample: Option<Instant>,
    csv: String,
}

impl SessionRecording {
    pub fn new(started: Instant) -> Self {
        let mut csv = String::from(
            "elapsed_ms,seq,valid_mask,fl_raw,fr_raw,rl_raw,rr_raw,fl_kg,fr_kg,rl_kg,rr_kg,left_share,pose_status,pose_frame_id,pose_age_ms",
        );
        for (_, joint) in JOINTS {
            write!(csv, ",{joint}_x_px,{joint}_y_px,{joint}_confidence").unwrap();
        }
        csv.push('\n');
        Self { started, last_sample: None, csv }
    }

    pub fn sample(
        &mut self,
        now: Instant,
        frame: &SensorFrame,
        kg: [Option<f64>; 4],
        left_share: Option<f64>,
        pose: Option<&PoseReading>,
    ) {
        if self.last_sample.is_some_and(|last| now - last < SAMPLE_INTERVAL) {
            return;
        }
        self.last_sample = Some(now);
        let elapsed = now.saturating_duration_since(self.started).as_millis();
        write!(self.csv, "{elapsed},{},{}", frame.seq, frame.valid_mask).unwrap();
        for (i, raw) in frame.raw.into_iter().enumerate() {
            self.csv.push(',');
            if frame.valid_mask & (1 << i) != 0 {
                write!(self.csv, "{raw}").unwrap();
            }
        }
        for measure in kg.into_iter().chain([left_share]) {
            self.csv.push(',');
            if let Some(value) = measure.filter(|value| value.is_finite()) {
                write!(self.csv, "{value:.5}").unwrap();
            }
        }

        let pose = pose.filter(|p| now.saturating_duration_since(p.at) <= MAX_POSE_AGE);
        if let Some(pose) = pose {
            let status = match pose.quality {
                PoseQuality::Valid => "full",
                PoseQuality::UpperBody => "upper_body",
                PoseQuality::LowConfidence => "low_confidence",
                PoseQuality::NoPerson => "no_person",
            };
            let age = now.saturating_duration_since(pose.at).as_millis();
            write!(self.csv, ",{status},{},{age}", pose.frame_id).unwrap();
        } else {
            self.csv.push_str(",unavailable,,");
        }

        for (index, _) in JOINTS {
            if let Some([x, y, confidence]) = pose.and_then(|p| observed_joint(p, index)) {
                write!(self.csv, ",{x:.2},{y:.2},{confidence:.3}").unwrap();
            } else {
                self.csv.push_str(",,,");
            }
        }
        self.csv.push('\n');
    }

    pub fn csv(&self) -> Option<&str> {
        self.last_sample.map(|_| self.csv.as_str())
    }
}

fn observed_joint(pose: &PoseReading, index: usize) -> Option<[f32; 3]> {
    if !pose.quality.is_trackable() || (pose.quality == PoseQuality::UpperBody && index >= 13) {
        return None;
    }
    let [x, y, confidence] = pose.keypoints?[index];
    let (width, height) = pose.size;
    (x > 0.0 && x < width as f32 && y > 0.0 && y < height as f32
        && confidence.is_finite() && confidence >= 0.5)
        .then_some([x, y, confidence])
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_treadle_readings_when_pose_is_missing_or_outdated() {
        let start = Instant::now();
        let mut record = SessionRecording::new(start);
        let frame = SensorFrame { seq: 7, raw: [111, 222, 333, 444], valid_mask: 15, version: 1, t_ms: [0; 4] };
        let upper = PoseReading {
            at: start,
            frame_id: 42,
            size: (100, 100),
            quality: PoseQuality::UpperBody,
            keypoints: Some([[20.0, 40.0, 0.9]; 17]),
        };
        let kg = [Some(1.0), Some(2.0), Some(3.0), Some(4.0)];
        assert_eq!(record.csv(), None);
        record.sample(start, &frame, kg, Some(0.4), Some(&upper));
        record.sample(start + Duration::from_millis(99), &frame, kg, Some(0.4), Some(&upper));
        record.sample(start + Duration::from_millis(100), &frame, kg, Some(0.4), None);
        record.sample(start + Duration::from_secs(2), &frame, kg, Some(0.4), Some(&upper));
        let rows: Vec<Vec<_>> = record.csv().unwrap().lines().map(|line| line.split(',').collect()).collect();
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().all(|row| row.len() == rows[0].len()));
        assert_eq!(&rows[1][12..18], &["upper_body", "42", "0", "20.00", "40.00", "0.900"]);
        assert!(rows[1][27..].iter().all(|col| col.is_empty()));
        for row in &rows[2..] {
            assert_eq!(&row[3..7], &["111", "222", "333", "444"]);
            assert_eq!(&row[7..12], &["1.00000", "2.00000", "3.00000", "4.00000", "0.40000"]);
            assert_eq!(row[12], "unavailable");
            assert!(row[13..].iter().all(|col| col.is_empty()));
        }
    }
}
