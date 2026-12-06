use crate::sensor::SensorFrame;
use serde::{Deserialize, Serialize};
use std::time::Duration;

// 實機到貨後依實測調整
const MIN_DELTA: f64 = 1000.0;
const STABLE_RANGE: f64 = 2000.0;
const MIN_SAMPLES: usize = 10;
const WINDOW_MS: u32 = 1000;
pub(crate) const TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Channel {
    FL,
    FR,
    RL,
    RR,
}

const CHANNELS: [Channel; 4] = [Channel::FL, Channel::FR, Channel::RL, Channel::RR];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Calibration {
    pub version: i64,
    pub created_at_ms: i64,
    pub offset: [Option<f64>; 4],
    pub scale: [Option<f64>; 4],
    pub weight_kg: [Option<f64>; 4],
    pub step: String,
}

impl Calibration {
    pub(crate) fn kg(&self, frame: &SensorFrame) -> [Option<f64>; 4] {
        std::array::from_fn(|index| {
            if frame.valid_mask & (1 << index) == 0 {
                return None;
            }
            Some((f64::from(frame.raw[index]) - self.offset[index]?) * self.scale[index]?)
        })
    }
}

pub(crate) struct Sampling {
    load: Option<(Channel, f64)>,
    first_ms: Option<[u32; 4]>,
    count: usize,
    sum: [f64; 4],
    min: [i32; 4],
    max: [i32; 4],
}

impl Sampling {
    pub(crate) fn new(
        load: Option<(Channel, f64)>,
        current: Option<&Calibration>,
    ) -> Result<Self, &'static str> {
        if let Some((channel, weight)) = load {
            let offset = current.and_then(|value| value.offset[channel as usize]);
            if offset.is_none() {
                return Err("請先歸零");
            }
            if !weight.is_finite() || weight <= 0.0 {
                return Err("砝碼重量必須是有限且大於 0 的數值");
            }
        }
        Ok(Self {
            load,
            first_ms: None,
            count: 0,
            sum: [0.0; 4],
            min: [i32::MAX; 4],
            max: [i32::MIN; 4],
        })
    }

    pub(crate) fn push(
        &mut self,
        frame: &SensorFrame,
        current: Option<&Calibration>,
    ) -> Result<Option<Calibration>, String> {
        let channels = match &self.load {
            Some((channel, _)) => std::slice::from_ref(channel),
            None => &CHANNELS,
        };
        self.count += 1;
        for &channel in channels {
            let index = channel as usize;
            if frame.valid_mask & (1 << index) == 0 {
                return Err(format!("{channel:?} 資料無效"));
            }
            self.sum[index] += f64::from(frame.raw[index]);
            self.min[index] = self.min[index].min(frame.raw[index]);
            self.max[index] = self.max[index].max(frame.raw[index]);
        }
        let first = self.first_ms.get_or_insert(frame.t_ms);
        if !channels.iter().all(|&channel| {
            let index = channel as usize;
            (WINDOW_MS..1 << 31).contains(&frame.t_ms[index].wrapping_sub(first[index]))
        }) {
            return Ok(None);
        }
        if self.count < MIN_SAMPLES {
            return Err("資料不足".into());
        }

        let mut next = current.cloned().unwrap_or_default();
        next.step = "tare".into();
        for &channel in channels {
            let index = channel as usize;
            if f64::from(self.max[index]) - f64::from(self.min[index]) > STABLE_RANGE {
                return Err("讀數不穩定".into());
            }
            let mean = self.sum[index] / self.count as f64;
            if let Some((_, weight)) = self.load {
                let delta = mean - next.offset[index].ok_or("請先歸零")?;
                if delta.abs() < MIN_DELTA {
                    return Err("讀數幾乎沒變，確認砝碼位置".into());
                }
                next.scale[index] = Some(weight / delta);
                next.weight_kg[index] = Some(weight);
                next.step = format!("{channel:?}");
            } else {
                next.offset[index] = Some(mean);
            }
        }
        Ok(Some(next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(raw: i32, mask: u8, ms: u32) -> SensorFrame {
        SensorFrame {
            version: 1,
            seq: 0,
            t_ms: [ms; 4],
            raw: [raw; 4],
            valid_mask: mask,
        }
    }

    fn collect(
        mut sampling: Sampling,
        frames: impl Iterator<Item = SensorFrame>,
        current: Option<&Calibration>,
    ) -> Result<Calibration, String> {
        for frame in frames {
            if let Some(result) = sampling.push(&frame, current)? {
                return Ok(result);
            }
        }
        panic!("sampling window did not finish");
    }

    #[test]
    fn tare_means_and_signed_scale() {
        let tare = Sampling::new(None, None).unwrap();
        let tare = collect(tare, (0..=10).map(|i| frame(i, 15, i as u32 * 100)), None).unwrap();
        assert_eq!(tare.offset, [Some(5.0); 4]);
        for delta in [-120_000, 120_000] {
            let sampling = Sampling::new(Some((Channel::FL, 5.0)), Some(&tare)).unwrap();
            let frames = (0..=10).map(|i| frame(5 + delta, 1, i * 100));
            let cal = collect(sampling, frames, Some(&tare)).unwrap();
            assert_eq!(cal.scale, [Some(5.0 / f64::from(delta)), None, None, None]);
            assert_eq!(
                cal.kg(&frame(5 + delta, 15, 0)),
                [Some(5.0), None, None, None]
            );
            assert_eq!(cal.kg(&frame(5 + delta, 14, 0)), [None; 4]);
        }
    }

    #[test]
    fn rejects_invalid_windows() {
        for (count, mask, spike, expected) in [
            (11, 14, 0, "FL 資料無效"),
            (9, 15, 0, "資料不足"),
            (11, 15, 3000, "讀數不穩定"),
        ] {
            let frames = (0..count)
                .map(|i| frame(if i == 0 { spike } else { 0 }, mask, i * 1000 / (count - 1)));
            let sampling = Sampling::new(None, None).unwrap();
            assert_eq!(collect(sampling, frames, None).unwrap_err(), expected);
        }
    }

    #[test]
    fn rejects_invalid_loads() {
        let tare = Calibration {
            offset: [Some(0.0); 4],
            ..Calibration::default()
        };
        assert_eq!(
            Sampling::new(Some((Channel::FL, 5.0)), None).err(),
            Some("請先歸零")
        );
        for weight in [0.0, f64::NAN] {
            let result = Sampling::new(Some((Channel::FL, weight)), Some(&tare));
            assert_eq!(result.err(), Some("砝碼重量必須是有限且大於 0 的數值"));
        }
        let sampling = Sampling::new(Some((Channel::FL, 5.0)), Some(&tare)).unwrap();
        let frames = (0..=10).map(|i| frame(10, 1, i * 100));
        assert_eq!(
            collect(sampling, frames, Some(&tare)).unwrap_err(),
            "讀數幾乎沒變，確認砝碼位置"
        );
    }
}
