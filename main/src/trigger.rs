use crate::sensor::SensorFrame;
use serde::{Deserialize, Serialize};

// 實機試踩後依實測調整
const PRESS_RATIO: f64 = 0.65;
const RELEASE_RATIO: f64 = 0.55;
const HOLD_MS: u32 = 100;
const MIN_TOTAL_KG: f64 = 5.0;
const ALL_VALID_MASK: u8 = 0x0F;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Left,
    Right,
}

#[derive(Default)]
struct SideState {
    pressed: bool,
    since: Option<u32>,
    last_t_ms: u32,
}

impl SideState {
    fn update(&mut self, side: Side, ratio: f64, t_ms: u32) -> Option<(Side, bool, u32)> {
        self.last_t_ms = t_ms;
        let active = if self.pressed {
            ratio <= RELEASE_RATIO
        } else {
            ratio >= PRESS_RATIO
        };
        if !active {
            self.since = None;
            return None;
        }
        let elapsed = t_ms.wrapping_sub(*self.since.get_or_insert(t_ms));
        if elapsed >= (1 << 31) {
            self.since = Some(t_ms);
            return None;
        }
        if elapsed >= HOLD_MS {
            self.pressed = !self.pressed;
            self.since = None;
            return Some((side, self.pressed, t_ms));
        }
        None
    }

    fn release(&mut self, side: Side) -> Option<(Side, bool, u32)> {
        self.since = None;
        std::mem::replace(&mut self.pressed, false).then_some((side, false, self.last_t_ms))
    }
}

#[derive(Default)]
pub(crate) struct Trigger {
    left: SideState,
    right: SideState,
}

impl Trigger {
    pub(crate) fn push(
        &mut self,
        frame: &SensorFrame,
        kg: [Option<f64>; 4],
    ) -> Vec<(Side, bool, u32)> {
        let [Some(fl), Some(fr), Some(rl), Some(rr)] = kg else {
            return Vec::new();
        };
        if frame.valid_mask & ALL_VALID_MASK != ALL_VALID_MASK
            || !(fl.is_finite() && fr.is_finite() && rl.is_finite() && rr.is_finite())
        {
            return Vec::new();
        }
        let (left, right) = (fl + rl, fr + rr);
        let total = left + right;
        if !total.is_finite() || total < MIN_TOTAL_KG {
            self.left.last_t_ms = frame.t_ms[0];
            self.right.last_t_ms = frame.t_ms[1];
            return self.release_all();
        }
        let mut events: Vec<_> = [
            self.left.update(Side::Left, left / total, frame.t_ms[0]),
            self.right.update(Side::Right, right / total, frame.t_ms[1]),
        ]
        .into_iter()
        .flatten()
        .collect();
        events.sort_by_key(|e| e.1);
        events
    }

    pub(crate) fn release_all(&mut self) -> Vec<(Side, bool, u32)> {
        [
            self.left.release(Side::Left),
            self.right.release(Side::Right),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(t_ms: u32, left_ratio: f64, total_kg: f64) -> (SensorFrame, [Option<f64>; 4]) {
        let (left, right) = (total_kg * left_ratio, total_kg * (1.0 - left_ratio));
        let frame = SensorFrame {
            version: 1,
            seq: 0,
            t_ms: [
                t_ms,
                t_ms.wrapping_add(1),
                t_ms.wrapping_add(2),
                t_ms.wrapping_add(3),
            ],
            raw: [0; 4],
            valid_mask: ALL_VALID_MASK,
        };
        (
            frame,
            [
                Some(left * 0.4),
                Some(right * 0.4),
                Some(left * 0.6),
                Some(right * 0.6),
            ],
        )
    }

    fn feed(t: &mut Trigger, steps: &[(u32, f64, f64)]) -> Vec<(Side, bool, u32)> {
        steps
            .iter()
            .flat_map(|&(ms, r, kg)| {
                let (f, k) = sample(ms, r, kg);
                t.push(&f, k)
            })
            .collect()
    }

    #[test]
    fn single_sustained_and_brief_presses() {
        let mut t = Trigger::default();
        assert_eq!(
            feed(
                &mut t,
                &[
                    (0, 0.7, 60.0),
                    (99, 0.7, 60.0),
                    (100, 0.7, 60.0),
                    (200, 0.5, 60.0),
                    (299, 0.5, 60.0),
                    (300, 0.5, 60.0)
                ]
            ),
            vec![(Side::Left, true, 100), (Side::Left, false, 300)]
        );
        let mut long = Trigger::default();
        let steps: Vec<_> = (0..=3000).step_by(20).map(|ms| (ms, 0.8, 60.0)).collect();
        assert_eq!(feed(&mut long, &steps), vec![(Side::Left, true, 100)]);

        let mut spike = Trigger::default();
        assert_eq!(
            feed(
                &mut spike,
                &[
                    (0, 0.7, 60.0),
                    (90, 0.7, 60.0),
                    (100, 0.6, 60.0),
                    (200, 0.7, 60.0),
                    (300, 0.7, 60.0),
                    (400, 0.5, 60.0),
                    (450, 0.5, 60.0),
                    (480, 0.8, 60.0),
                    (600, 0.8, 60.0),
                ]
            ),
            vec![(Side::Left, true, 300)]
        );
    }

    #[test]
    fn alternating_low_weight_invalid_and_wraparound() {
        let mut t = Trigger::default();
        assert_eq!(
            feed(
                &mut t,
                &[
                    (0, 0.7, 60.0),
                    (100, 0.7, 60.0),
                    (200, 0.5, 60.0),
                    (300, 0.5, 60.0),
                    (400, 0.3, 60.0),
                    (500, 0.3, 60.0),
                    (600, 0.5, 60.0),
                    (700, 0.5, 60.0)
                ]
            ),
            vec![
                (Side::Left, true, 100),
                (Side::Left, false, 300),
                (Side::Right, true, 501),
                (Side::Right, false, 701)
            ]
        );
        assert_eq!(
            feed(
                &mut t,
                &[
                    (800, 0.8, 4.9),
                    (950, 0.8, 4.9),
                    (1000, 0.8, 60.0),
                    (1100, 0.8, 60.0),
                    (1120, 0.8, 4.9)
                ]
            ),
            vec![(Side::Left, true, 1100), (Side::Left, false, 1120)]
        );
        let (mut f, mut kg) = sample(1200, 0.8, 60.0);
        kg[3] = None;
        assert!(t.push(&f, kg).is_empty());
        f.t_ms = [1400; 4];
        assert!(t.push(&f, kg).is_empty());
        let (mut bad, full) = sample(1500, 0.8, 60.0);
        bad.valid_mask = 0x07;
        assert!(t.push(&bad, full).is_empty());
        bad.t_ms = [1700; 4];
        assert!(t.push(&bad, full).is_empty());
        assert_eq!(
            feed(&mut t, &[(u32::MAX - 50, 0.7, 60.0), (50, 0.7, 60.0)]),
            vec![(Side::Left, true, 50)]
        );
    }
}
